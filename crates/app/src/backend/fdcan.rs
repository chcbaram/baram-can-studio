//! stm32g4-fdcan 보드 백엔드 (USB CDC, baram-can-proto 패킷).
//! 원본: `stm32g4-fdcan/software/fdcan-gui/lib/cmd.py` (Cmd, CmdThread).

use std::io::{ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use baram_can_core::log::Dir;
use baram_can_proto::boot::{self, FirmTag, VersionResp};
use baram_can_proto::can::{Filter, Frame, OpenOpt};
use baram_can_proto::dev::{self, feature, DevInfo};
use baram_can_proto::timing::{Timing, TimingConst};
use baram_can_proto::{cmd, err, packet, PacketType, Parser};

use super::{BusState, BusStatus, Caps, Device, Emitter, ErrKind, Event, FwStep, Kind, Lvl, Target};

/// stm32g4-fdcan USB CDC 의 VID/PID (원본 btnScan 과 같음).
pub const VID: u16 = 0x0483;
pub const PID: u16 = 0x5740;
/// PC 쪽 파서 버퍼 (원본 CmdPacket.data 4096).
const RX_BUF: usize = 4096;
const TIMEOUT: Duration = Duration::from_millis(500);
/// 패킷(명령) 통신용 baud. 펌웨어는 이 값을 보고 USB 를 패킷으로 쓴다 (115200 은 CLI 모드에서 CLI 터미널).
const PACKET_BAUD: u32 = 600;
/// 보내기(쓰기) 대기 시간. 읽기(20 ms, 수신 스레드가 멈춤 신호를 보려고 짧게)와 따로 둔다:
/// 보드가 잠깐 USB 를 읽지 못하면(송신 FIFO 가 차서 기다리는 등) 20 ms 로는 보내기가 실패했다.
const WRITE_TIMEOUT: Duration = Duration::from_millis(500);

/// `all_ports` 면 VID/PID 가 달라도 USB 시리얼 전부를 fdcan 후보로 보여 준다 (원본의 "모든 포트" 동작).
pub fn scan(all_ports: bool) -> Vec<Target> {
    let mut out = Vec::new();
    let Ok(ports) = serialport::available_ports() else { return out };
    for p in ports {
        let serialport::SerialPortType::UsbPort(u) = &p.port_type else { continue };
        // macOS 는 tty.* 와 cu.* 가 같이 나온다. cu.* 만 쓴다.
        if cfg!(target_os = "macos") && p.port_name.starts_with("/dev/tty.") {
            continue;
        }
        let is_fdcan = u.vid == VID && u.pid == PID;
        if !all_ports && !is_fdcan {
            continue;
        }
        let desc = format!(
            "{:04X}:{:04X} {} S/N {}",
            u.vid,
            u.pid,
            u.product.as_deref().unwrap_or(""),
            u.serial_number.as_deref().unwrap_or("-")
        );
        out.push(Target { kind: Kind::Fdcan, name: p.port_name, desc });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// 장치 주기 송신 슬롯 하나 (작업 스레드와 수신 스레드가 같이 본다).
struct Slot {
    key: u64,
    /// 보낸 수 (화면의 송신 목록 "개수")
    count: Arc<AtomicU64>,
    /// 보드가 보낸 TX 레코드를 이 슬롯 것으로 알아볼 때 (ID · 종류)
    id: u32,
    ext: bool,
}
type Slots = Arc<Mutex<Vec<Option<Slot>>>>;

/// 받은 패킷 한 개 (파서 버퍼에서 복사한 것). RESP 만 작업 스레드로 온다.
#[derive(Debug, Clone)]
struct Resp {
    cmd: u16,
    err: u16,
    data: Vec<u8>,
}

pub struct Fdcan {
    port: Box<dyn serialport::SerialPort>,
    resp_rx: Receiver<Resp>,
    stop: Arc<AtomicBool>,
    rx_thread: Option<JoinHandle<()>>,
    version: Option<VersionResp>,
    /// 판 2 장치 정보. 판 1 보드(DEV_INFO 를 모름)는 None.
    info: Option<DevInfo>,
    caps: Caps,
    slots: Slots,
}

impl Fdcan {
    pub fn open(name: &str, em: Emitter) -> Result<Self, String> {
        // USB CDC 지만 baud 가 뜻이 있다: 펌웨어가 PC 가 정한 baud 로 USB 를 어떻게 쓸지 고른다
        // (`stm32g4-fdcan-fw/src/ap/thread/manage/mode.cpp`). 보드 모드가 RS485 면 600 일 때만 패킷이고
        // 아니면 RS485 로 그대로 넘기며, CLI 모드면 115200 이 CLI 터미널이다. 그래서 원본처럼 늘 600 으로 연다.
        let open = |baud| serialport::new(name, baud).timeout(Duration::from_millis(20)).open();
        // macOS 의 serialport 는 baud 를 IOSSIOSPEED ioctl 로 넣는데, pty(가짜 장치)에서는 ENOTTY 로 실패한다.
        // baud 0 이면 그 ioctl 을 건너뛴다.
        let port = match open(PACKET_BAUD) {
            Err(_) if cfg!(target_os = "macos") => open(0),
            r => r,
        }
        .map_err(|e| e.to_string())?;
        let _ = port.clear(serialport::ClearBuffer::All);
        let reader = port.try_clone().map_err(|e| e.to_string())?;
        // 복제한 읽기 쪽은 20 ms 그대로, 이 쪽(쓰기)만 길게
        let mut port = port;
        port.set_timeout(WRITE_TIMEOUT).map_err(|e| e.to_string())?;
        let (resp_tx, resp_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let slots: Slots = Arc::new(Mutex::new(Vec::new()));
        let slots2 = slots.clone();
        // 송신 확인 장치면 슬롯 번호가 없는 TX 레코드는 PC 가 보낸 것 (아니면 예전 펌웨어의 슬롯 TX)
        let confirm = Arc::new(AtomicBool::new(false));
        let confirm2 = confirm.clone();
        let h = thread::Builder::new()
            .name("fdcan-rx".into())
            .spawn(move || rx_loop(reader, resp_tx, em, stop2, slots2, confirm2))
            .map_err(|e| e.to_string())?;
        let mut d = Fdcan { port, resp_rx, stop, rx_thread: Some(h), version: None, info: None, caps: V1_CAPS, slots };
        // 원본: 열고 0.1 초 기다린 뒤 묻는다 (펌웨어가 baud 를 보고 USB 쓰임새를 바꾸는 시간)
        thread::sleep(Duration::from_millis(100));

        // 원본: 100 ms 타임아웃으로 버전 읽기를 세 번까지 시도. 실패하면 연결하지 않는다.
        for _ in 0..3 {
            if let Ok(p) = d.request(cmd::BOOT_VERSION, &[], Duration::from_millis(100)) {
                d.version = VersionResp::decode(&p.data).ok();
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        if d.version.is_none() {
            Box::new(d).close();
            return Err("no version response (not an stm32g4-fdcan?)".into());
        }
        // 판 2 인지 묻는다. 판 1 은 ERR_CMD_NO_CMD 로 답한다 (또는 답이 없다) → 예전 기능 그대로.
        if let Ok(p) = d.request(cmd::DEV_INFO, &[], Duration::from_millis(200)) {
            if let Some(info) = DevInfo::decode(&p.data).ok().filter(|i| i.proto >= dev::PROTO_VERSION) {
                d.caps = caps_of(&info);
                d.info = Some(info);
                confirm.store(d.caps.tx_confirm, Ordering::Relaxed);
                // 비트 타이밍 범위 (리눅스 can_bittiming_const 와 같은 항목)
                if info.has(feature::BIT_TIMING) {
                    d.caps.timing = d
                        .request(cmd::CAN_TIMING_CONST, &[], Duration::from_millis(200))
                        .ok()
                        .and_then(|p| TimingConst::decode(&p.data).ok());
                }
                lock(&d.slots).resize_with(d.caps.periodic_slots as usize, || None);
            }
        }
        Ok(d)
    }

    fn send(&mut self, ptype: PacketType, cmd: u16, data: &[u8]) -> Result<(), String> {
        let mut buf = vec![0u8; packet::encoded_len(data.len())];
        let n = packet::encode(&mut buf, ptype, cmd, err::OK, data).map_err(|e| format!("{e:?}"))?;
        self.port.write_all(&buf[..n]).map_err(|e| match e.kind() {
            ErrorKind::TimedOut => "the board is not reading (busy or stuck)".to_string(),
            _ => e.to_string(),
        })
    }

    /// 원본 `sendCmdRxResp`. 남아 있던 응답을 버리고, 보내고, 기다린다.
    fn request(&mut self, cmd: u16, data: &[u8], timeout: Duration) -> Result<Resp, String> {
        while self.resp_rx.try_recv().is_ok() {}
        self.send(PacketType::Cmd, cmd, data)?;
        loop {
            match self.resp_rx.recv_timeout(timeout) {
                // 다른 명령의 늦은 응답은 버린다.
                Ok(p) if p.cmd != cmd => continue,
                Ok(p) if p.err != err::OK => return Err(err::name(p.err).into()),
                Ok(p) => return Ok(p),
                Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => {
                    return Err(err::name(err::CMD_RX_TIMEOUT).into())
                }
            }
        }
    }
}

impl Device for Fdcan {
    fn caps(&self) -> Caps {
        self.caps
    }

    fn version(&self) -> Option<VersionResp> {
        self.version
    }

    fn dev_info(&self) -> Option<DevInfo> {
        self.info
    }

    /// 판 2 보드면 옵션 바이트(자동 재전송 · bus-off 복구)를 붙인다.
    fn can_open(&mut self, opt: &OpenOpt) -> Result<(), String> {
        let mut b = [0u8; OpenOpt::LEN_FLAGS];
        // 정밀 수신은 장치가 되면 늘 켠다 (설정할 것이 없다)
        let opt = OpenOpt { rx2: self.caps.rx2, timing: opt.timing.filter(|_| self.caps.timing.is_some()), ..*opt };
        // 직접 정한 비트 타이밍은 먼저 맡기고, 열 때 옵션 bit3 으로 쓴다
        if let Some(t) = opt.timing {
            let mut tb = [0u8; Timing::LEN];
            t.encode(&mut tb).map_err(|e| format!("{e:?}"))?;
            self.request(cmd::CAN_TIMING_SET, &tb, TIMEOUT).map_err(|e| format!("bit timing: {e}"))?;
        }
        let n = if self.caps.open_flags { opt.encode_flags(&mut b) } else { opt.encode(&mut b) }
            .map_err(|e| format!("{e:?}"))?;
        self.request(cmd::CAN_OPEN, &b[..n], TIMEOUT).map(|_| ())
    }

    fn can_close(&mut self) -> Result<(), String> {
        self.request(cmd::CAN_CLOSE, &[], TIMEOUT).map(|_| ())
    }

    fn can_send(&mut self, f: &Frame) -> Result<(), String> {
        let mut b = [0u8; Frame::MAX_LEN];
        let n = f.encode(&mut b).map_err(|e| format!("{e:?}"))?;
        self.send(PacketType::Can, cmd::CAN_DATA, &b[..n])
    }

    fn set_filter(&mut self, f: &Filter) -> Result<(), String> {
        let mut b = [0u8; Filter::LEN];
        f.encode(&mut b).map_err(|e| format!("{e:?}"))?;
        self.request(cmd::CAN_SET_FILTER, &b, TIMEOUT).map(|_| ())
    }

    fn get_timing(&mut self) -> Result<Timing, String> {
        let p = self.request(cmd::CAN_TIMING_GET, &[], TIMEOUT)?;
        Timing::decode(&p.data).map_err(|e| format!("{e:?}"))
    }

    fn get_filter(&mut self) -> Result<Filter, String> {
        let p = self.request(cmd::CAN_GET_FILTER, &[], TIMEOUT)?;
        Filter::decode(&p.data).map_err(|e| format!("{e:?}"))
    }

    fn led(&mut self) -> Result<(), String> {
        self.request(cmd::BOOT_LED, &[], TIMEOUT).map(|_| ())
    }

    /// 빈 슬롯(같은 key 면 그 슬롯)에 넣는다. 보드는 실행 중이면 데이터만 바꾸고, 주기가 바뀌면 새로 센다.
    fn periodic_start(
        &mut self,
        key: u64,
        frame: &Frame,
        period: Duration,
        count: &Arc<AtomicU64>,
    ) -> Result<bool, String> {
        let slot = {
            let s = lock(&self.slots);
            s.iter()
                .position(|x| x.as_ref().is_some_and(|x| x.key == key))
                .or_else(|| s.iter().position(Option::is_none))
        };
        let Some(slot) = slot else { return Ok(false) };
        let mut b = [0u8; 10 + 6 + 64];
        let period_us = period.as_micros().clamp(100, u32::MAX as u128) as u32;
        let n = baram_can_proto::rx2::encode_periodic_set(slot as u8, period_us, 0, frame, &mut b)
            .map_err(|e| format!("{e:?}"))?;
        self.request(cmd::CAN_PERIODIC_SET, &b[..n], TIMEOUT)?;
        lock(&self.slots)[slot] = Some(Slot {
            key,
            count: count.clone(),
            id: frame.id,
            ext: frame.id_type == baram_can_proto::can::IdType::Ext,
        });
        Ok(true)
    }

    fn periodic_stop(&mut self, key: u64) -> Result<bool, String> {
        let slot = lock(&self.slots).iter().position(|x| x.as_ref().is_some_and(|x| x.key == key));
        let Some(slot) = slot else { return Ok(false) };
        lock(&self.slots)[slot] = None;
        self.request(cmd::CAN_PERIODIC_STOP, &[slot as u8], TIMEOUT).map(|_| true)
    }

    fn periodic_forget(&mut self) {
        for s in lock(&self.slots).iter_mut() {
            *s = None;
        }
    }

    /// 규격 7.2 (원본 `down_firm.py` 와 같은 순서). 실행 중인 펌웨어가 받아 두는 곳(외부 플래시)에 쓰고,
    /// FW_VERIFY 가 OK 일 때만 FW_UPDATE 를 보낸다 — 부트로더는 받아 둔 것을 검사하지 않고 지우기 때문.
    fn fw_update(
        &mut self,
        image: &[u8],
        name: &str,
        progress: &mut dyn FnMut(FwStep, usize, usize),
    ) -> Result<(), String> {
        let size = image.len() as u32;
        let step = |what: &str, r: Result<Resp, String>| r.map(|_| ()).map_err(|e| format!("{what}: {e}"));
        let mut b = [0u8; 8 + boot::WRITE_CHUNK];

        let n = boot::encode_begin(name, size, &mut b[..68]).map_err(|e| format!("{e:?}"))?;
        step("begin", self.request(cmd::BOOT_FW_BEGIN, &b[..n], TIMEOUT))?;

        progress(FwStep::Erase, 0, 1);
        let n = boot::encode_erase(0, boot::SIZE_TAG + size, &mut b).map_err(|e| format!("{e:?}"))?;
        // 외부 플래시 64 KB 블록마다 최대 3 s
        step("erase", self.request(cmd::BOOT_FW_ERASE, &b[..n], Duration::from_secs(10)))?;
        progress(FwStep::Erase, 1, 1);

        for (i, chunk) in image.chunks(boot::WRITE_CHUNK).enumerate() {
            let off = i * boot::WRITE_CHUNK;
            progress(FwStep::Write, off, image.len());
            let n = boot::encode_write(boot::SIZE_TAG + off as u32, chunk, &mut b).map_err(|e| format!("{e:?}"))?;
            // 한 번은 다시 시도한다 (USB 가 잠깐 늦을 때)
            let r = self.request(cmd::BOOT_FW_WRITE, &b[..n], TIMEOUT);
            let r = if r.is_err() { self.request(cmd::BOOT_FW_WRITE, &b[..n], TIMEOUT) } else { r };
            step(&format!("write at {off}"), r)?;
        }
        progress(FwStep::Write, image.len(), image.len());

        let tag = FirmTag {
            fw_addr: boot::SIZE_TAG,
            fw_size: size,
            fw_crc: baram_can_proto::crc::crc16(image) as u32,
            tag_crc: 0,
        };
        let mut t = [0u8; FirmTag::LEN];
        tag.encode(&mut t).map_err(|e| format!("{e:?}"))?;
        let n = boot::encode_write(0, &t, &mut b).map_err(|e| format!("{e:?}"))?;
        step("write tag", self.request(cmd::BOOT_FW_WRITE, &b[..n], TIMEOUT))?;

        progress(FwStep::Verify, 0, 1);
        step("verify", self.request(cmd::BOOT_FW_VERIFY, &[], Duration::from_secs(2)))?;
        step("end", self.request(cmd::BOOT_FW_END, &[], TIMEOUT))?;
        progress(FwStep::Verify, 1, 1);

        progress(FwStep::Install, 0, 1);
        step("update", self.request(cmd::BOOT_FW_UPDATE, &[], Duration::from_secs(1)))
    }

    fn close(mut self: Box<Self>) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.rx_thread.take() {
            let _ = h.join();
        }
    }
}

/// 판 1 보드 (원본 stm32g4-fdcan 펌웨어): 규격 4 절의 기본값.
const V1_CAPS: Caps = Caps {
    fd: true,
    hw_filter: true,
    modes: true,
    firmware_update: true,
    led: true,
    bus_state: false,
    open_flags: false,
    rx2: false,
    periodic_slots: 0,
    tx_confirm: false,
    timing: None,
};

fn caps_of(i: &DevInfo) -> Caps {
    Caps {
        fd: i.has(feature::FD),
        hw_filter: i.has(feature::HW_FILTER),
        modes: i.has(feature::MODES),
        firmware_update: i.has(feature::FW_UPDATE),
        led: i.has(feature::LED),
        bus_state: i.has(feature::BUS_STATUS),
        open_flags: i.has(feature::OPEN_FLAGS),
        rx2: i.has(feature::OPEN_FLAGS) && i.has(feature::RX2),
        periodic_slots: if i.has(feature::PERIODIC) { i.periodic_slots } else { 0 },
        tx_confirm: i.has(feature::OPEN_FLAGS) && i.has(feature::RX2) && i.has(feature::TX_CONFIRM),
        // 연결할 때 CAN_TIMING_CONST 로 채운다
        timing: None,
    }
}

fn bus_status(b: &dev::BusStatus) -> BusStatus {
    BusStatus {
        state: match b.state {
            0 => BusState::Active,
            1 => BusState::Warning,
            2 => BusState::Passive,
            _ => BusState::BusOff,
        },
        tec: b.tec,
        rec: b.rec,
        last: ErrKind::from_lec(b.lec).or(ErrKind::from_lec(b.dlec)),
        bus_off: b.bus_off,
        errors: b.errors,
    }
}

/// 보드 시각(µs, u32) → 앱 시간 축(µs). 규격 8.1 의 PC 쪽.
/// - 기준(offset) = "받은 시각 − 보드 시각" 의 최솟값 (USB 지연이 가장 짧았던 때). 더 작은 값이 오면 바로 고친다.
/// - 발진기 오차(±50 ppm)로 기준이 조금씩 움직이므로 10 초마다 그동안의 최솟값으로 다시 잡는다.
/// - 프레임 사이 간격은 보드 시각 그대로라 µs 단위로 정확하다.
struct BoardClock {
    unwrap: baram_can_proto::rx2::Unwrap,
    offset: Option<i64>,
    win_min: i64,
    win_start: std::time::Instant,
}

const CLOCK_WINDOW: Duration = Duration::from_secs(10);

impl BoardClock {
    fn new() -> Self {
        Self { unwrap: Default::default(), offset: None, win_min: i64::MAX, win_start: std::time::Instant::now() }
    }

    /// 보드 시각을 이어 붙인다 (순서대로 넣는다).
    fn board(&mut self, t: u32) -> u64 {
        self.unwrap.push(t)
    }

    /// `board` 시각의 일이 앱 시각 `pc` 에 도착했다.
    fn observe(&mut self, board: u64, pc: u64) {
        let c = pc as i64 - board as i64;
        self.win_min = self.win_min.min(c);
        match self.offset {
            Some(o) if c >= o => {
                if self.win_start.elapsed() >= CLOCK_WINDOW {
                    self.offset = Some(self.win_min);
                    self.win_min = i64::MAX;
                    self.win_start = std::time::Instant::now();
                }
            }
            _ => self.offset = Some(c),
        }
    }

    fn to_app(&self, board: u64) -> u64 {
        (board as i64 + self.offset.unwrap_or(0)).max(0) as u64
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn rx_loop(
    mut port: Box<dyn serialport::SerialPort>,
    resp_tx: Sender<Resp>,
    em: Emitter,
    stop: Arc<AtomicBool>,
    slots: Slots,
    confirm: Arc<AtomicBool>,
) {
    let mut parser: Box<Parser<RX_BUF>> = Box::new(Parser::new());
    let mut buf = [0u8; 4096];
    // 한 번 읽은 묶음의 CAN 프레임. 기록에는 묶음마다 한 번에 넣는다 (잠금 한 번, 같은 시각).
    let mut frames: Vec<Frame> = Vec::with_capacity(64);
    // RX2: 보드가 찍은 시각과 프레임
    let mut timed: Vec<(u64, Dir, Frame)> = Vec::with_capacity(256);
    let mut clock = BoardClock::new();
    // 장치가 놓친 수 (지난 CAN_STAT): 늘면 그 시각에 놓친 줄
    let mut lost_before: u32 = 0;
    // 못 보낸 수 (지난 CAN_STAT) 와 마지막으로 로그에 알린 때: 늘면 알리되 10 초에 한 번까지
    let mut tx_drop_before: u32 = 0;
    let mut tx_drop_told: Option<std::time::Instant> = None;
    while !stop.load(Ordering::Relaxed) {
        let n = match port.read(&mut buf) {
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::TimedOut => continue,
            Err(e) => {
                em.send_quiet(Event::Log(Lvl::Err, format!("rx error: {e}")));
                em.send(Event::Disconnected);
                break;
            }
        };
        let mut woke = false;
        frames.clear();
        timed.clear();
        let arrived = em.now_us();
        for &b in &buf[..n] {
            let Some(r) = parser.push(b) else { continue };
            let p = match r {
                Ok(p) => p,
                Err(e) => {
                    em.send_quiet(Event::Log(Lvl::Warn, format!("rx {e:?}")));
                    woke = true;
                    continue;
                }
            };
            match p.ptype {
                PacketType::Resp => {
                    let _ = resp_tx.send(Resp { cmd: p.cmd, err: p.err, data: p.data.to_vec() });
                }
                PacketType::Can if p.cmd == cmd::CAN_DATA => {
                    if let Ok(f) = Frame::decode(p.data) {
                        frames.push(f);
                    }
                }
                // 정밀 수신 (RX2): 레코드 묶음. 보드 시각을 이어 붙이고, 마지막 레코드로 앱 시간 축 기준을 고친다
                PacketType::Can if p.cmd == cmd::CAN_RX => {
                    let start = timed.len();
                    for r in baram_can_proto::rx2::records(p.data) {
                        match r {
                            // 버스 오류 레코드 → 오류 줄
                            Ok(r) if r.err.is_some() => {
                                let [kind, phase, tec, rec] = r.err.unwrap_or_default();
                                let info = baram_can_core::log::ErrInfo { kind, phase, tec, rec };
                                timed.push((clock.board(r.t_us), Dir::Err, info.frame()));
                            }
                            Ok(r) => {
                                let mut f = r.frame;
                                // 보드 시각 칸(ms, 16 비트)도 채운다 (표의 HW 시각 열)
                                f.timestamp = (r.t_us / 1000) as u16;
                                // 보드가 보낸 것은 TX 줄 (송신 확인이면 실제로 나간 것만, 나간 시각으로).
                                // 주기 송신 슬롯이 보낸 것이면 그 슬롯의 개수를 바로 올린다
                                let dir = if r.tx { Dir::Tx } else { Dir::Rx };
                                if r.tx {
                                    let s = lock(&slots);
                                    let slot = match r.slot {
                                        Some(n) => s.get(n as usize).and_then(Option::as_ref),
                                        // 예전 펌웨어(송신 확인 없음): TX 레코드는 슬롯 것뿐이라 ID 로 찾는다
                                        None if !confirm.load(Ordering::Relaxed) => {
                                            let ext = f.id_type == baram_can_proto::can::IdType::Ext;
                                            s.iter().flatten().find(|s| s.id == f.id && s.ext == ext)
                                        }
                                        None => None,
                                    };
                                    if let Some(x) = slot {
                                        x.count.fetch_add(1, Ordering::Relaxed);
                                    }
                                }
                                timed.push((clock.board(r.t_us), dir, f));
                            }
                            Err(e) => {
                                em.send_quiet(Event::Log(Lvl::Warn, format!("rx record {e:?}")));
                                break;
                            }
                        }
                    }
                    if let Some(&(b, _, _)) = timed.last().filter(|_| timed.len() > start) {
                        clock.observe(b, arrived);
                    }
                }
                // 장치 주기 송신 슬롯: 보낸 수를 맞추고, 스스로 멈춘 슬롯은 화면에 알린다
                PacketType::Event if p.cmd == cmd::CAN_PERIODIC_STAT => {
                    let mut s = lock(&slots);
                    for st in baram_can_proto::rx2::slot_stats(p.data) {
                        let Some(e) = s.get_mut(st.slot as usize) else { continue };
                        if let Some(x) = e.as_ref() {
                            x.count.store(st.sent as u64, Ordering::Relaxed);
                            if !st.active {
                                em.send_quiet(Event::PeriodicStopped(x.key));
                                *e = None;
                            }
                        }
                    }
                    woke = true;
                }
                PacketType::Event if p.cmd == cmd::CAN_STAT => {
                    if let Ok(s) = baram_can_proto::rx2::Stat::decode(p.data) {
                        let b = clock.board(s.t_us);
                        clock.observe(b, arrived);
                        // 버스를 다시 열면 장치의 수가 0 부터라 작아진다
                        let lost = s.lost();
                        if lost > lost_before {
                            timed.push((b, Dir::Lost, baram_can_core::log::lost_frame(lost - lost_before)));
                        }
                        lost_before = lost;
                        if s.tx_drop > tx_drop_before && tx_drop_told.is_none_or(|t| t.elapsed().as_secs() >= 10) {
                            let msg = format!(
                                "{} TX frame(s) not sent (no ACK, bus-off or cancelled; {} since open)",
                                s.tx_drop - tx_drop_before,
                                s.tx_drop
                            );
                            em.send_quiet(Event::Log(Lvl::Warn, msg));
                            tx_drop_before = s.tx_drop;
                            tx_drop_told = Some(std::time::Instant::now());
                        } else if s.tx_drop < tx_drop_before {
                            // 다시 열었다 (장치의 수가 0 부터)
                            tx_drop_before = s.tx_drop;
                        }
                        em.send_quiet(Event::Stat(s));
                        woke = true;
                    }
                }
                // 버스 상태 알림 (판 2)
                PacketType::Event if p.cmd == cmd::CAN_ERR_INFO => {
                    if let Ok(b) = dev::BusStatus::decode(p.data) {
                        em.send_quiet(Event::BusStatus(bus_status(&b)));
                        woke = true;
                    }
                }
                PacketType::Log => {
                    em.send_quiet(Event::DeviceLog(String::from_utf8_lossy(p.data).into_owned()));
                    woke = true;
                }
                _ => {}
            }
        }
        if !frames.is_empty() {
            em.rx(&frames);
            woke = true;
        }
        if !timed.is_empty() {
            for (t, _, _) in timed.iter_mut() {
                *t = clock.to_app(*t);
            }
            // 보드는 받은 것 · 보낸 것(TX 이벤트) · 오류를 인터럽트 순서로 넣어 µs 단위로 앞뒤가 바뀔 수 있다.
            // 기록은 시각이 거꾸로 오면 앞 시각으로 올리므로 여기서 시각 순으로 (같은 시각은 들어온 순서대로)
            timed.sort_by_key(|(t, _, _)| *t);
            em.rx_at(&timed);
            woke = true;
        }
        // 한 번 읽은 묶음마다 한 번만 깨운다 (프레임마다 깨우면 화면이 바빠진다).
        if woke {
            em.wake();
        }
    }
}
