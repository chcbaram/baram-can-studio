//! 가상 장치 — 장치 없이 기능을 시험할 때 쓴다 (모든 OS, python 필요 없음).
//!
//! ```text
//!  Virtual 1 ─┐
//!  Virtual 2 ─┼── 가상 버스 (앱 안, 전역) ──┬── 가짜 ECU: 주기 프레임
//!             │                            └── OBD 요청(7DF 02 01 xx)에 응답(7E8)
//! ```
//!
//! - NORMAL: 보낸 프레임을 버스의 다른 가상 장치가 받는다 (CAN 처럼 보낸 장치 자신은 받지 않는다).
//! - LOOPBACK: 보낸 프레임이 자기에게만 돌아온다 (STM32 내부 루프백과 같음). 버스로는 안 나간다.
//! - MONITOR: 받기만 한다. 보내기는 오류.
//! - 하드웨어 필터: 펌웨어와 같은 규칙 (STD · EXT 필터 하나씩, MASK 는 (id & mask) == (filter & mask),
//!   RANGE 는 id1 ≤ id ≤ id2, 안 걸리면 버림). 처음에는 둘 다 모두 받기.
//! - 비트레이트는 보지 않는다 (서로 달라도 받는다).
//! - 버스 상태: 오류 카운터(TEC · REC)를 ISO 규칙대로 세고, 상태가 바뀌면 `Event::BusStatus` 를 보낸다.
//!   오류는 `ctl fault CH noack|noise|off` 로 건 고장에서만 난다 (가짜 ECU 가 늘 ACK 하므로).
//!   bus-off 는 자동 복구면 바로 돌아오고(카운터 0, bus-off 횟수 +1), 수동이면 다시 열 때까지 그대로.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use baram_can_proto::boot::VersionResp;
use baram_can_proto::can::{Filter, FilterType, Frame, FrameFormat, IdType, Mode, OpenOpt};

use super::{BusState, BusStatus, Caps, Device, Emitter, ErrKind, Event, Fault, Kind, Target};

/// 목록에 보이는 가상 장치 수.
const COUNT: usize = 2;

pub fn scan() -> Vec<Target> {
    (1..=COUNT)
        .map(|i| Target {
            kind: Kind::Virtual,
            name: format!("Virtual {i}"),
            desc: "simulated device on a shared virtual bus (no hardware)".into(),
        })
        .collect()
}

pub fn open(name: &str, em: Emitter) -> Result<Box<dyn Device>, String> {
    VirtualDev::open(name, em).map(|d| Box::new(d) as Box<dyn Device>)
}

// ── 가상 버스 ────────────────────────────────────────────

struct Node {
    id: u64,
    tx: Sender<Frame>,
    /// CAN 이 열려 있고 그 모드. 닫혀 있으면 None.
    mode: Option<Mode>,
    /// [STD, EXT] 필터.
    filters: [Filter; 2],
    fault: Fault,
    err: ErrCount,
    em: Emitter,
}

/// 오류 카운터와 마지막으로 화면에 알린 것.
#[derive(Default)]
struct ErrCount {
    tec: u16,
    rec: u16,
    bus_off: bool,
    last: Option<ErrKind>,
    sent: Option<(BusStatus, Instant)>,
    /// bus-off 를 알아서 복구한다 (`OpenOpt::manual_recovery` 가 아니면).
    auto: bool,
    bus_off_count: u32,
    errors: u32,
}

/// 오류 줄 하나를 기록에 (실제 장치의 오류 레코드처럼, 지금 시각으로).
fn err_row(em: &Emitter, e: &ErrCount, kind: ErrKind) {
    let code = match kind {
        ErrKind::Stuff => 1,
        ErrKind::Form => 2,
        ErrKind::Ack => 3,
        ErrKind::Bit1 => 4,
        ErrKind::Bit0 => 5,
        ErrKind::Crc => 6,
    };
    let info =
        baram_can_core::log::ErrInfo { kind: code, phase: 0, tec: e.tec.min(255) as u8, rec: e.rec.min(255) as u8 };
    em.rx_at(&[(em.now_us(), baram_can_core::log::Dir::Err, info.frame())]);
}

/// 카운터만 바뀌었을 때 알리는 간격 (받을 때마다 보내면 이벤트가 너무 많다). 상태가 바뀌면 바로.
const STATUS_EVERY: Duration = Duration::from_millis(200);

impl ErrCount {
    fn status(&self) -> BusStatus {
        let state = if self.bus_off { BusState::BusOff } else { BusState::from_counters(self.tec, self.rec) };
        BusStatus {
            state,
            tec: self.tec,
            rec: self.rec,
            last: self.last,
            bus_off: self.bus_off_count,
            errors: self.errors,
        }
    }

    /// 보내기 오류: TEC +8. passive 에서 ACK 오류는 늘리지 않는다 (ISO 11898-1 의 예외 — 혼자 있는 노드가
    /// bus-off 로 빠지지 않게). 255 를 넘으면 bus-off.
    fn tx_error(&mut self, kind: ErrKind) {
        self.last = Some(kind);
        self.errors += 1;
        let passive = self.tec >= 128 || self.rec >= 128;
        if kind == ErrKind::Ack && passive {
            return;
        }
        self.tec += 8;
        if self.tec > 255 {
            self.bus_off = true;
            self.bus_off_count += 1;
        }
    }

    /// 자동 복구: BUS-OFF 를 알린 뒤 바로 돌아온다 (실제는 128 × 11 비트 뒤).
    fn auto_recover(&mut self, em: &Emitter) {
        if self.bus_off && self.auto {
            self.bus_off = false;
            self.tec = 0;
            self.rec = 0;
            self.report(em);
        }
    }

    fn rx_error(&mut self, kind: ErrKind) {
        self.last = Some(kind);
        self.errors += 1;
        self.rec = (self.rec + 1).min(128);
    }

    fn tx_ok(&mut self) {
        self.tec = self.tec.saturating_sub(1);
    }

    fn rx_ok(&mut self) {
        // passive 에서 잘 받으면 119 ~ 127 로 내려온다 (ISO). 여기서는 127 로.
        self.rec = if self.rec > 127 { 127 } else { self.rec.saturating_sub(1) };
    }

    /// 상태가 바뀌었거나 카운터가 바뀌고 조금 지났으면 화면에 알린다.
    fn report(&mut self, em: &Emitter) {
        let now = self.status();
        let due = match self.sent {
            None => true,
            Some((s, at)) => s.state != now.state || (s != now && at.elapsed() >= STATUS_EVERY),
        };
        if due {
            self.sent = Some((now, Instant::now()));
            em.send(Event::BusStatus(now));
        }
    }
}

#[derive(Default)]
struct Bus {
    nodes: Vec<Node>,
    next_id: u64,
}

impl Bus {
    /// 버스에 실린 프레임을 열린 장치들에게 (보낸 장치 `from` 은 빼고).
    /// bus-off 인 장치는 받지 않는다. Noise 고장이 걸린 장치는 받은 것을 오류로 버린다.
    fn deliver(&mut self, from: Option<u64>, f: &Frame) {
        for n in &mut self.nodes {
            if n.mode.is_none() || Some(n.id) == from || n.err.bus_off {
                continue;
            }
            if n.fault == Fault::Noise {
                n.err.rx_error(ErrKind::Form);
                err_row(&n.em, &n.err, ErrKind::Form);
                n.err.report(&n.em);
                continue;
            }
            if n.err.rec > 0 {
                n.err.rx_ok();
                n.err.report(&n.em);
            }
            if pass(&n.filters, f) {
                let _ = n.tx.send(*f);
            }
        }
    }

    fn any_open(&self) -> bool {
        self.nodes.iter().any(|n| n.mode.is_some())
    }
}

fn bus() -> &'static Mutex<Bus> {
    static BUS: OnceLock<Mutex<Bus>> = OnceLock::new();
    BUS.get_or_init(|| {
        // 가짜 ECU 는 버스가 처음 쓰일 때 한 번 띄우고, 열린 장치가 없으면 쉰다.
        thread::Builder::new().name("virtual-ecu".into()).spawn(ecu).expect("spawn virtual ecu");
        Mutex::new(Bus::default())
    })
}

fn lock() -> std::sync::MutexGuard<'static, Bus> {
    bus().lock().unwrap_or_else(|e| e.into_inner())
}

fn accept_all(id_type: IdType) -> Filter {
    Filter { ftype: FilterType::Mask, id_type, id1: 0, id2: 0 }
}

fn pass(filters: &[Filter; 2], f: &Frame) -> bool {
    let flt = &filters[if f.id_type == IdType::Ext { 1 } else { 0 }];
    match flt.ftype {
        FilterType::Mask => (f.id & flt.id2) == (flt.id1 & flt.id2),
        FilterType::Range => (flt.id1..=flt.id2).contains(&f.id),
    }
}

// ── 가짜 ECU ─────────────────────────────────────────────

/// 버스에 흐르는 주기 프레임과 OBD 응답. 1 ms 마다 깨어 때가 된 것을 보낸다.
fn ecu() {
    let t0 = Instant::now();
    let mut tick: u64 = 0;
    loop {
        thread::sleep(Duration::from_millis(1));
        let ms = t0.elapsed().as_millis() as u64;
        if ms <= tick {
            continue;
        }
        let mut bus = lock();
        if !bus.any_open() {
            tick = ms;
            continue;
        }
        while tick < ms {
            tick += 1;
            for f in ecu_frames(tick) {
                bus.deliver(None, &f);
            }
        }
    }
}

/// `ms` 시각에 버스에 나가는 가짜 ECU 프레임.
fn ecu_frames(ms: u64) -> Vec<Frame> {
    let std = |id, d: &[u8]| Frame::new(id, IdType::Std, FrameFormat::Classic, d).unwrap();
    let mut v = Vec::new();
    let n = ms / 10;
    if ms % 10 == 0 {
        // 엔진: 카운터 · 회전수(천천히 오르내림)
        let rpm = 800 + ((n % 400) as i64 - 200).unsigned_abs() as u16 * 10;
        let [hi, lo] = rpm.to_be_bytes();
        v.push(std(0x100, &[n as u8, 0x00, hi, lo, 0x56, 0x78, 0x9A, (n as u8).wrapping_mul(3)]));
    }
    if ms % 50 == 3 {
        v.push(std(0x123, &[0x11, 0x22, (ms / 50) as u8, 0x44]));
    }
    if ms % 100 == 5 {
        let e = Frame::new(0x18DA_F110, IdType::Ext, FrameFormat::Classic, &[0x02, 0x10, 0x03]).unwrap();
        v.push(e);
        let fd = Frame::new(0x2A0, IdType::Std, FrameFormat::FdBrs, &[(ms / 100) as u8; 12]).unwrap();
        v.push(fd);
    }
    if ms % 20 == 9 {
        v.push(motor(ms));
    }
    if ms % 1000 == 7 {
        v.push(std(0x700, &[0x05])); // 살아 있음 (heartbeat)
    }
    v
}

/// 모터 (0x210, 20 ms): 속도가 -1500 ~ 1500 rpm 사이를 4 초 주기로 오르내리고, 위치는 속도를 적분한 값.
/// `examples/virtual-ecu.dbc` 의 MOTOR 와 같은 배치:
/// speed i16 LE ×0.1 rpm (바이트 0-1), position i32 LE ×0.01 deg (2-5), current i8 ×0.1 A (6), state/temp (7).
fn motor(ms: u64) -> Frame {
    // 삼각파: 0 → 1500 → 0 → -1500 → 0 (4 초)
    let ph = (ms % 4000) as i64;
    let rpm_x10: i64 = match ph {
        0..=999 => ph * 15,
        1000..=1999 => (2000 - ph) * 15,
        2000..=2999 => -(ph - 2000) * 15,
        _ => -(4000 - ph) * 15,
    };
    // 위치(0.01 deg) = ∫ rpm dt: rpm × 360 deg/rev ÷ 60 s × t
    let cycles = (ms / 4000) as i64;
    let pos = position_x100(ph) + cycles * position_x100(4000);
    let current_x10 = (rpm_x10 / 150).clamp(-127, 127) as i8;
    // 바이트 7: 상태 (비트 0-1: 0 STOP, 1 RUN, 2 FAULT) + 온도 (비트 2-7, 20 + n degC)
    let state: u8 = if rpm_x10 == 0 { 0 } else { 1 };
    let temp = (20 + (ms / 1000) % 40) as u8;
    let mut d = [0u8; 8];
    d[0..2].copy_from_slice(&(rpm_x10 as i16).to_le_bytes());
    d[2..6].copy_from_slice(&(pos as i32).to_le_bytes());
    d[6] = current_x10 as u8;
    d[7] = state | ((temp - 20) << 2);
    Frame::new(0x210, IdType::Std, FrameFormat::Classic, &d).unwrap()
}

/// 4 초 주기 안에서 `ph` ms 까지 돈 각도 (0.01 deg 단위). 삼각파 속도의 적분.
fn position_x100(ph: i64) -> i64 {
    // rpm(t) 를 1 ms 씩 더한다 (짧아서 그대로 계산)
    let mut acc = 0i64;
    for t in 0..ph {
        let r = match t {
            0..=999 => t * 15,
            1000..=1999 => (2000 - t) * 15,
            2000..=2999 => -(t - 2000) * 15,
            _ => -(4000 - t) * 15,
        };
        // 1 rpm = 6 deg/s. 0.1 rpm × 6 deg/s × 1 ms = 0.0006 deg = 0.06 (0.01 deg 단위) → ×6 하고 끝에 /100
        acc += r * 6;
    }
    acc / 100
}

/// OBD-II 요청(7DF 02 01 PID)에 대한 응답(7E8 03 41 PID 값...). 아니면 None.
fn obd_reply(f: &Frame) -> Option<Frame> {
    let d = f.payload();
    if f.id != 0x7DF || f.id_type != IdType::Std || d.len() < 3 || d[1] != 0x01 {
        return None;
    }
    let pid = d[2];
    let data: &[u8] = match pid {
        0x0C => &[0x04, 0x41, 0x0C, 0x1A, 0xF8], // 회전수 1726 rpm
        0x0D => &[0x03, 0x41, 0x0D, 0x3C],       // 속도 60 km/h
        0x05 => &[0x03, 0x41, 0x05, 0x7B],       // 냉각수 83 °C
        _ => &[0x03, 0x41, pid, 0x00],
    };
    let mut b = [0u8; 8];
    b[..data.len()].copy_from_slice(data);
    Frame::new(0x7E8, IdType::Std, FrameFormat::Classic, &b).ok()
}

// ── 장치 ────────────────────────────────────────────────

pub struct VirtualDev {
    id: u64,
    stop: Arc<AtomicBool>,
    rx_thread: Option<JoinHandle<()>>,
}

impl VirtualDev {
    fn open(name: &str, em: Emitter) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let id = {
            let mut b = lock();
            b.next_id += 1;
            let id = b.next_id;
            let filters = [accept_all(IdType::Std), accept_all(IdType::Ext)];
            b.nodes.push(Node {
                id,
                tx,
                mode: None,
                filters,
                fault: Fault::None,
                err: ErrCount::default(),
                em: em.clone(),
            });
            id
        };
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let h = thread::Builder::new()
            .name(format!("virtual-rx-{name}"))
            .spawn(move || rx_loop(rx, em, stop2))
            .map_err(|e| e.to_string())?;
        Ok(Self { id, stop, rx_thread: Some(h) })
    }

    fn with_node<R>(&self, f: impl FnOnce(&mut Node) -> R) -> Option<R> {
        lock().nodes.iter_mut().find(|n| n.id == self.id).map(f)
    }
}

/// 버스에서 온 프레임을 묶음으로 기록에 넣는다 (실제 장치의 수신 스레드와 같은 방식).
fn rx_loop(rx: Receiver<Frame>, em: Emitter, stop: Arc<AtomicBool>) {
    let mut batch = Vec::with_capacity(64);
    while !stop.load(Ordering::Relaxed) {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(f) => batch.push(f),
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        }
        while batch.len() < 256 {
            match rx.try_recv() {
                Ok(f) => batch.push(f),
                Err(_) => break,
            }
        }
        em.rx(&batch);
        em.wake();
        batch.clear();
    }
}

impl Device for VirtualDev {
    fn caps(&self) -> Caps {
        Caps {
            fd: true,
            hw_filter: true,
            modes: true,
            firmware_update: false,
            led: true,
            bus_state: true,
            open_flags: true,
            rx2: false,
            periodic_slots: 0,
            tx_confirm: false,
            timing: None,
        }
    }

    fn version(&self) -> Option<VersionResp> {
        virtual_version()
    }

    /// 열면 컨트롤러를 처음부터: 카운터 0, bus-off 풀림. 고장은 선 문제라 그대로 둔다.
    fn can_open(&mut self, opt: &OpenOpt) -> Result<(), String> {
        self.with_node(|n| {
            n.mode = Some(opt.mode);
            n.err = ErrCount { auto: !opt.manual_recovery, ..Default::default() };
            n.err.report(&n.em);
        })
        .ok_or("virtual device is gone".into())
    }

    fn can_close(&mut self) -> Result<(), String> {
        self.with_node(|n| n.mode = None);
        Ok(())
    }

    /// 고장이 있으면 프레임은 버스에 실리지 않고 TEC 만 오른다. 지금 펌웨어처럼 one-shot 이라 다시 보내지 않고,
    /// 보내기 자체는 성공으로 돌려준다 (송신 확인은 펌웨어 A4 뒤). bus-off 면 보내기 실패.
    fn can_send(&mut self, f: &Frame) -> Result<(), String> {
        let mut b = lock();
        let me = b.nodes.iter_mut().find(|n| n.id == self.id).ok_or("virtual device is gone")?;
        if me.err.bus_off {
            return Err("bus-off".into());
        }
        match me.mode {
            None => Err("CAN is not open".into()),
            Some(Mode::Monitor) => Err("MONITOR mode: listen only".into()),
            Some(Mode::Loopback) => {
                if pass(&me.filters, f) {
                    let _ = me.tx.send(*f);
                }
                Ok(())
            }
            Some(Mode::Normal) => {
                match me.fault {
                    Fault::None => {
                        if me.err.tec > 0 {
                            me.err.tx_ok();
                            me.err.report(&me.em);
                        }
                    }
                    Fault::NoAck | Fault::Noise => {
                        let kind = if me.fault == Fault::NoAck { ErrKind::Ack } else { ErrKind::Bit0 };
                        me.err.tx_error(kind);
                        err_row(&me.em, &me.err, kind);
                        me.err.report(&me.em);
                        me.err.auto_recover(&me.em);
                        return Ok(());
                    }
                }
                b.deliver(Some(self.id), f);
                if let Some(r) = obd_reply(f) {
                    b.deliver(None, &r);
                }
                Ok(())
            }
        }
    }

    fn set_filter(&mut self, f: &Filter) -> Result<(), String> {
        let i = if f.id_type == IdType::Ext { 1 } else { 0 };
        self.with_node(|n| n.filters[i] = *f).ok_or("virtual device is gone".into())
    }

    /// 마지막으로 바꾼 쪽(STD 가 기본)을 돌려준다.
    fn get_filter(&mut self) -> Result<Filter, String> {
        self.with_node(|n| {
            let ext = n.filters[1];
            if ext != accept_all(IdType::Ext) {
                ext
            } else {
                n.filters[0]
            }
        })
        .ok_or("virtual device is gone".into())
    }

    fn led(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn fault(&mut self, f: Fault) -> Result<(), String> {
        self.with_node(|n| n.fault = f).ok_or("virtual device is gone".into())
    }

    fn close(mut self: Box<Self>) {
        lock().nodes.retain(|n| n.id != self.id);
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.rx_thread.take() {
            let _ = h.join();
        }
    }
}

/// 장치 정보 화면에 보일 가짜 버전.
fn virtual_version() -> Option<VersionResp> {
    let ver = |v: &str, n: &str| {
        let mut b = Vec::with_capacity(72);
        b.extend_from_slice(&0x5645_5220u32.to_le_bytes());
        for s in [v, n] {
            let mut f = [0u8; 32];
            f[..s.len()].copy_from_slice(s.as_bytes());
            b.extend_from_slice(&f);
        }
        b.extend_from_slice(&0u32.to_le_bytes());
        b
    };
    let mut all = ver("V0.0.0", "VIRTUAL-BOOT");
    all.extend(ver("V0.0.0", "VIRTUAL-CAN"));
    all.extend(ver("", ""));
    VersionResp::decode(&all).ok()
}

#[cfg(test)]
mod tests {
    //! 가상 버스는 전역이라, 서로 끼어들지 않게 시험 하나에 모았다.
    use super::*;
    use crate::backend::{event_bus, spawn_worker, ChId, Event, Job};
    use crate::backend::{BusState, BusStatus, ErrKind, Fault};
    use crate::recorder::Shared;
    use baram_can_core::log::Dir;

    fn std(id: u32, d: &[u8]) -> Frame {
        Frame::new(id, IdType::Std, FrameFormat::Classic, d).unwrap()
    }

    fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(3);
        while !ok() {
            assert!(Instant::now() < end, "timeout: {what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn rx_ids(rec: &Shared, ch: ChId) -> Vec<u32> {
        rec.lock().msgs.iter().filter(|e| e.ch == ch && e.dir == Dir::Rx).map(|e| e.frame.id).collect()
    }

    #[test]
    fn virtual_bus() {
        let rec = Shared::new(100_000);
        let (bus, events) = event_bus(rec.clone(), || {});
        let [t1, t2]: [Target; 2] = scan().try_into().unwrap();
        let j1 = spawn_worker(&bus, 1);
        let j2 = spawn_worker(&bus, 2);
        j1.send(Job::Connect(t1)).unwrap();
        j2.send(Job::Connect(t2)).unwrap();
        let normal = crate::settings::ChCfg::default().open_opt();
        j1.send(Job::CanOpen(normal, None)).unwrap();
        j2.send(Job::CanOpen(normal, None)).unwrap();
        let mut opened = 0;
        while opened < 2 {
            if let (_, Event::CanOpened(true)) = events.recv_timeout(Duration::from_secs(3)).expect("open") {
                opened += 1;
            }
        }

        // 가짜 ECU 프레임이 두 장치 모두에 온다
        wait_until("ecu 0x100 on both", || rx_ids(&rec, 1).contains(&0x100) && rx_ids(&rec, 2).contains(&0x100));

        // NORMAL: 1 이 보낸 것은 2 만 받는다
        j1.send(Job::CanSend(std(0x555, &[1]), None)).unwrap();
        wait_until("0x555 on ch2", || rx_ids(&rec, 2).contains(&0x555));
        thread::sleep(Duration::from_millis(50));
        assert!(!rx_ids(&rec, 1).contains(&0x555), "sender must not receive its own frame");

        // OBD 요청 → 7E8 응답이 버스에 (두 장치 모두)
        j1.send(Job::CanSend(std(0x7DF, &[0x02, 0x01, 0x0D, 0, 0, 0, 0, 0]), None)).unwrap();
        wait_until("obd reply", || rx_ids(&rec, 1).contains(&0x7E8) && rx_ids(&rec, 2).contains(&0x7E8));

        // 필터: 2 가 STD 0x123 만 받게 (MASK 7FF)
        let f = Filter { ftype: FilterType::Mask, id_type: IdType::Std, id1: 0x123, id2: 0x7FF };
        j2.send(Job::CanSetFilter(f)).unwrap();
        thread::sleep(Duration::from_millis(50));
        let since = rec.lock().msgs.next_seq();
        thread::sleep(Duration::from_millis(300));
        let std_after: Vec<u32> = rec
            .lock()
            .msgs
            .iter()
            .filter(|e| e.seq >= since && e.ch == 2 && e.dir == Dir::Rx && e.frame.id_type == IdType::Std)
            .map(|e| e.frame.id)
            .collect();
        assert!(!std_after.is_empty() && std_after.iter().all(|&id| id == 0x123), "filtered: {std_after:X?}");

        // 열 때 필터를 같이 보낸다: 2 를 EXT 0x18DAF110 만으로 다시 열면, 앞의 STD 필터는 모두 받기로 되돌아간다
        // (늘 필터 하나만). 걸린 뒤 보드에서 읽은 필터가 CanFilter 로 온다.
        j2.send(Job::CanClose).unwrap();
        let fx = Filter { ftype: FilterType::Mask, id_type: IdType::Ext, id1: 0x18DA_F110, id2: 0x1FFF_FFFF };
        j2.send(Job::CanOpen(normal, Some(fx))).unwrap();
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match events.recv_timeout(left).expect("filter event") {
                // 앞의 STD 필터를 걸 때 온 것은 건너뛴다
                (2, Event::CanFilter(got)) if got == fx => break,
                _ => continue,
            }
        }
        let since = rec.lock().msgs.next_seq();
        thread::sleep(Duration::from_millis(300));
        let after: Vec<(IdType, u32)> = rec
            .lock()
            .msgs
            .iter()
            .filter(|e| e.seq >= since && e.ch == 2 && e.dir == Dir::Rx)
            .map(|e| (e.frame.id_type, e.frame.id))
            .collect();
        assert!(after.contains(&(IdType::Std, 0x100)), "std back to all: {after:X?}");
        assert!(after.iter().filter(|(t, _)| *t == IdType::Ext).all(|(_, id)| *id == 0x18DA_F110), "{after:X?}");

        // LOOPBACK: 다시 열면 보낸 것이 자기에게만
        j1.send(Job::CanClose).unwrap();
        j1.send(Job::CanOpen(crate::settings::ChCfg { mode: 2, ..Default::default() }.open_opt(), None)).unwrap();
        j1.send(Job::CanSend(std(0x666, &[2]), None)).unwrap();
        wait_until("loopback on ch1", || rx_ids(&rec, 1).contains(&0x666));
        assert!(!rx_ids(&rec, 2).contains(&0x666), "loopback must not reach the bus");

        // MONITOR: 보내기는 실패 (기록에 TX 가 안 남는다)
        j2.send(Job::CanClose).unwrap();
        j2.send(Job::CanOpen(crate::settings::ChCfg { mode: 1, ..Default::default() }.open_opt(), None)).unwrap();
        j2.send(Job::CanSend(std(0x777, &[3]), None)).unwrap();
        thread::sleep(Duration::from_millis(100));
        assert!(!rec.lock().msgs.iter().any(|e| e.frame.id == 0x777), "monitor mode must not send");

        // 버스 상태. 상태가 바뀔 때마다 BusStatus 가 온다.
        let until = |ch: ChId, want: BusState| -> BusStatus {
            let end = Instant::now() + Duration::from_secs(3);
            loop {
                let left = end.saturating_duration_since(Instant::now());
                match events.recv_timeout(left).unwrap_or_else(|_| panic!("ch {ch}: no {want:?}")) {
                    (c, Event::BusStatus(b)) if c == ch && b.state == want => return b,
                    _ => continue,
                }
            }
        };
        // 1 을 NORMAL 로 다시 열면 Active, 카운터 0
        j1.send(Job::CanClose).unwrap();
        j1.send(Job::CanOpen(normal, None)).unwrap();
        assert_eq!(until(1, BusState::Active).tec, 0);
        // ACK 없음: 보낼 때마다 TEC +8 → 96 에서 Warning, 128 에서 Passive, 그 뒤로는 그대로 (bus-off 안 됨)
        j1.send(Job::Fault(Fault::NoAck)).unwrap();
        for i in 0..30 {
            j1.send(Job::CanSend(std(0x300, &[i]), None)).unwrap();
        }
        assert_eq!(until(1, BusState::Warning).tec, 96);
        let b = until(1, BusState::Passive);
        assert_eq!((b.tec, b.last), (128, Some(ErrKind::Ack)));
        thread::sleep(Duration::from_millis(100));
        assert!(!rx_ids(&rec, 2).contains(&0x300), "no ACK: the frame never made it");
        // 선 문제: TEC 가 계속 올라 bus-off. 자동 복구(기본)면 바로 Active 로 돌아오고 bus-off 횟수가 1
        j1.send(Job::Fault(Fault::Noise)).unwrap();
        for i in 0..20 {
            j1.send(Job::CanSend(std(0x301, &[i]), None)).unwrap();
        }
        assert_eq!(until(1, BusState::BusOff).last, Some(ErrKind::Bit0));
        let back = until(1, BusState::Active);
        assert_eq!((back.bus_off, back.tec), (1, 0));
        // 수동 복구로 열면 bus-off 에 머문다 (다시 열어야)
        let manual = crate::settings::ChCfg { bus_off_auto: false, ..Default::default() }.open_opt();
        j1.send(Job::CanClose).unwrap();
        j1.send(Job::CanOpen(manual, None)).unwrap();
        for i in 0..40 {
            j1.send(Job::CanSend(std(0x302, &[i]), None)).unwrap();
        }
        until(1, BusState::BusOff);
        // 고장을 풀고 다시 열면 Active, 카운터 0
        j1.send(Job::Fault(Fault::None)).unwrap();
        j1.send(Job::CanClose).unwrap();
        j1.send(Job::CanOpen(normal, None)).unwrap();
        assert_eq!(until(1, BusState::Active), BusStatus::default());
        // 받기 쪽: 2 에 noise 를 걸면 가짜 ECU 프레임이 모두 오류 → REC 가 올라 Passive, 풀면 내려와 Active
        j2.send(Job::Fault(Fault::Noise)).unwrap();
        assert_eq!(until(2, BusState::Passive).rec, 128);
        // 오류마다 기록에 오류 줄 (form, ID 별 통계에는 들어가지 않는다)
        let errs = rec.lock().msgs.iter().filter(|e| e.ch == 2 && e.dir == Dir::Err).count();
        assert!(errs >= 128, "error rows {errs}");
        assert!(rec.lock().stats.iter().all(|(k, _)| k.dir.is_frame()));
        j2.send(Job::Fault(Fault::None)).unwrap();
        until(2, BusState::Active);
    }

    /// 가상 ECU 프레임을 예제 DBC(`examples/virtual-ecu.dbc`)로 해석하면 그럴듯한 값이 나온다.
    #[test]
    fn example_dbc_matches_virtual_ecu() {
        let (db, bad) = baram_can_core::dbc::parse(include_str!("../../../../examples/virtual-ecu.dbc"));
        assert!(bad.is_empty(), "{bad:?}");
        // 1 초 지점: 속도 최대 1500 rpm
        let f = motor(1000);
        let v = db.for_frame(&f).unwrap().decode(f.payload());
        let get = |n: &str| v.iter().find(|x| x.signal.name == n).unwrap().phys;
        assert!((get("speed") - 1500.0).abs() < 0.01);
        assert!(get("position") > 0.0);
        assert_eq!(v.iter().find(|x| x.signal.name == "state").unwrap().label(), Some("RUN"));
        // OBD 응답: 회전수 1726 rpm (0x1AF8 / 4)
        let req = Frame::new(0x7DF, IdType::Std, FrameFormat::Classic, &[2, 1, 0x0C, 0, 0, 0, 0, 0]).unwrap();
        let r = obd_reply(&req).unwrap();
        let v = db.for_frame(&r).unwrap().decode(r.payload());
        assert_eq!(v.iter().find(|x| x.signal.name == "engine_rpm").unwrap().phys, 1726.0);
        // 엔진 0x100 의 rpm (바이트 2-3 빅 엔디언)
        let e = ecu_frames(10).into_iter().find(|f| f.id == 0x100).unwrap();
        let rpm = db.for_frame(&e).unwrap().decode(e.payload())[1].phys;
        assert!((800.0..=2800.0).contains(&rpm), "{rpm}");
    }
}
