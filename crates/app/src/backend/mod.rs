//! CAN 장치 백엔드와 작업 스레드.
//!
//! 화면은 어떤 장치인지 모른다. `Job` 을 보내고 `Event` 를 받을 뿐이다.
//! 장치마다 할 수 있는 일이 다르므로 `Caps` 로 화면에서 탭·버튼을 켜고 끈다.
//!
//! | 백엔드 | 상태 | 비고 |
//! |---|---|---|
//! | `fdcan` | 동작 | stm32g4-fdcan USB CDC 전용 프로토콜 (baram-can-proto) |
//! | `slcan` | 자리만 | Lawicel ASCII. CANable 등. FD 는 펌웨어마다 다름 |
//! | `socketcan` | 자리만 | Linux 전용. can0 / vcan0 |
//! | `virtual_dev` | 동작 | 앱 안의 가상 장치 · 가상 버스 · 가짜 ECU (장치 없이 시험) |
//!
//! 스레드 구조 (baram-ecat 과 같은 틀). 장치(채널) 하나마다 작업 스레드 하나:
//! - 화면(egui): 채널마다 `Job` 을 보내고, 모든 채널의 `(ChId, Event)` 를 한 곳에서 받아 그린다.
//!   블로킹 I/O 를 하지 않는다.
//! - 작업 스레드 (채널마다): `Job` 을 하나씩 처리한다. 응답을 기다리는 명령은 여기서 기다린다.
//!   한 장치가 응답을 기다리는 동안 다른 장치는 막히지 않는다. `Job` 보내는 쪽을 버리면 장치를 닫고 끝난다.
//! - 수신 스레드: 백엔드가 직접 띄운다. 받은 것을 `Event` 로 화면에 보낸다.

pub mod fdcan;
pub mod slcan;
pub mod socketcan;
pub mod virtual_dev;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use baram_can_proto::boot::VersionResp;
use baram_can_proto::dev::DevInfo;

use crate::recorder::Shared;
use baram_can_proto::can::{Filter, FilterType, Frame, IdType, OpenOpt};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Kind {
    Fdcan,
    Slcan,
    SocketCan,
    /// 앱 안의 가상 장치 (장치 없이 시험).
    Virtual,
}

impl Kind {
    pub const fn label(self) -> &'static str {
        match self {
            Kind::Fdcan => "stm32g4-fdcan",
            Kind::Slcan => "slcan",
            Kind::SocketCan => "SocketCAN",
            Kind::Virtual => "virtual",
        }
    }
}

/// 백엔드가 할 수 있는 일. 화면은 이것만 보고 기능을 켠다.
// firmware_update 는 다음 단계에서 쓴다.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Caps {
    pub fd: bool,
    pub hw_filter: bool,
    pub modes: bool,
    pub firmware_update: bool,
    pub led: bool,
    /// 버스 상태(active · warning · passive · bus-off)와 오류 카운터를 알려 준다 (`Event::BusStatus`).
    pub bus_state: bool,
    /// 열 때 자동 재전송 · bus-off 복구를 고를 수 있다 (`OpenOpt::retransmit` · `manual_recovery`).
    pub open_flags: bool,
    /// 정밀 수신: 장치가 µs 시각을 찍고 묶어 보내며, 놓친 수를 알려 준다 (`Event::Stat`).
    pub rx2: bool,
    /// 장치가 자기 시계로 주기 송신하는 슬롯 수 (0 이면 PC 가 보낸다).
    pub periodic_slots: u8,
    /// 송신 확인: 실제로 나간 프레임만 장치가 TX 레코드로 알려 준다 (나간 시각). 이때 앱은 보낸 순간을 기록하지 않는다.
    pub tx_confirm: bool,
    /// 비트 타이밍을 직접 정할 수 있다: 장치의 클럭 · 범위 (앱이 그 안에서 계산한다).
    pub timing: Option<baram_can_proto::timing::TimingConst>,
}

/// CAN 컨트롤러의 오류 상태 (ISO 11898-1). 카운터가 오르면 Active → Warning(96) → Passive(128) → Bus-off(256).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BusState {
    #[default]
    Active,
    /// TEC 또는 REC 가 96 이상. 아직 보통처럼 주고받는다.
    Warning,
    /// TEC 또는 REC 가 128 이상. 오류를 알릴 때 버스를 덮지 못한다.
    Passive,
    /// TEC 가 255 를 넘었다. 버스에서 빠진다 (주고받지 않음). 다시 열어야 돌아온다.
    BusOff,
}

impl BusState {
    pub const fn label(self) -> &'static str {
        match self {
            BusState::Active => "ACTIVE",
            BusState::Warning => "WARNING",
            BusState::Passive => "PASSIVE",
            BusState::BusOff => "BUS-OFF",
        }
    }

    /// 카운터로 정한다 (bus-off 는 카운터가 아니라 그 순간 정해지므로 따로).
    pub fn from_counters(tec: u16, rec: u16) -> Self {
        match tec.max(rec) {
            0..=95 => BusState::Active,
            96..=127 => BusState::Warning,
            _ => BusState::Passive,
        }
    }
}

/// 마지막 오류 종류 (FDCAN PSR.LEC 와 같은 갈래). 가상 장치는 몇 가지만 내고, 나머지는 펌웨어 A3 가 쓴다.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrKind {
    Stuff,
    Form,
    Ack,
    Bit1,
    Bit0,
    Crc,
}

impl ErrKind {
    /// FDCAN LEC 값 (1 stuff … 6 CRC). 0 · 7 은 없음.
    pub const fn from_lec(v: u8) -> Option<Self> {
        match v {
            1 => Some(ErrKind::Stuff),
            2 => Some(ErrKind::Form),
            3 => Some(ErrKind::Ack),
            4 => Some(ErrKind::Bit1),
            5 => Some(ErrKind::Bit0),
            6 => Some(ErrKind::Crc),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            ErrKind::Stuff => "stuff",
            ErrKind::Form => "form",
            ErrKind::Ack => "ack",
            ErrKind::Bit1 => "bit1",
            ErrKind::Bit0 => "bit0",
            ErrKind::Crc => "crc",
        }
    }
}

/// 버스 상태 한 번 (장치가 바뀔 때 보낸다).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BusStatus {
    pub state: BusState,
    /// 송신 오류 카운터 (0 ~ 255, bus-off 면 256 이상으로 볼 수 있다).
    pub tec: u16,
    /// 수신 오류 카운터 (0 ~ 127, passive 면 128).
    pub rec: u16,
    pub last: Option<ErrKind>,
    /// 버스를 연 뒤 bus-off 가 된 횟수.
    pub bus_off: u32,
    /// 버스를 연 뒤 프로토콜 오류 수.
    pub errors: u32,
}

/// 펌웨어 업데이트 단계 (규격 7.2). 화면은 진행 막대 옆에 보인다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FwStep {
    Erase,
    Write,
    Verify,
    /// 보드가 다시 시작하며 바꿔 끼운다. 다시 붙으면 끝.
    Install,
}

impl FwStep {
    pub const ALL: [FwStep; 4] = [FwStep::Erase, FwStep::Write, FwStep::Verify, FwStep::Install];
}

/// 가상 장치에 거는 고장 (버스 상태 화면 시험용, `ctl fault`). 실제 장치는 받지 않는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fault {
    #[default]
    None,
    /// 아무도 ACK 하지 않는다 (버스에 혼자). 보낼 때마다 TEC +8, passive 에서 멈춘다 (ISO 예외).
    NoAck,
    /// 선 · 비트레이트 문제: 보내면 TEC +8 (bus-off 까지), 받는 프레임은 모두 오류로 버리고 REC +1.
    Noise,
}

impl Fault {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "off" | "none" => Some(Fault::None),
            "noack" => Some(Fault::NoAck),
            "noise" => Some(Fault::Noise),
            _ => None,
        }
    }
}

/// 연결할 대상 하나 (장치 목록의 한 줄).
#[derive(Debug, Clone)]
pub struct Target {
    pub kind: Kind,
    /// 시리얼 포트 경로 또는 인터페이스 이름 (can0).
    pub name: String,
    pub desc: String,
}

/// 채널 번호. 화면이 채널을 만들 때 붙인다. 실행할 때마다 새로 매기므로 저장하지 않는다.
pub type ChId = u8;

/// 모든 백엔드의 장치 목록.
/// `all_ports` 면 VID/PID 가 달라도 모든 USB 시리얼 포트를 fdcan 후보로 넣는다.
pub fn scan(all_ports: bool) -> Vec<Target> {
    let mut v = fdcan::scan(all_ports);
    // 시험용: USB 가 아닌 포트(pty, 가상 시리얼)를 fdcan 으로 붙인다. 쉼표로 여러 개.
    // 예) BARAM_CAN_PORT=/dev/ttys012,/dev/ttys013
    if let Ok(ports) = std::env::var("BARAM_CAN_PORT") {
        for p in ports.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            v.push(Target { kind: Kind::Fdcan, name: p.into(), desc: "BARAM_CAN_PORT".into() });
        }
    }
    // slcan · SocketCAN 은 자기 방식으로 장치를 알아보므로 늘 찾는다.
    v.extend(slcan::scan());
    v.extend(socketcan::scan());
    // 가상 장치는 늘 맨 아래에 (장치 없이 시험)
    v.extend(virtual_dev::scan());
    v
}

/// 화면 → 작업 스레드.
#[derive(Debug)]
pub enum Job {
    Connect(Target),
    /// 끊긴 장치에 다시 붙어 본다 (자동 다시 연결, 1 초마다). 실패해도 로그를 남기지 않는다.
    Reconnect(Target),
    Disconnect,
    /// 버스를 연다. 하드웨어 필터가 있으면 연 뒤에 보낸다 (펌웨어는 열려 있을 때만 필터를 받고,
    /// 보드를 다시 꽂으면 필터를 잊는다).
    CanOpen(OpenOpt, Option<Filter>),
    CanClose,
    CanSetFilter(Filter),
    /// 한 번 보낸다. 응답을 기다리지 않는다. 보낸 순간 기록(TX)에 넣고 `count` 를 올린다.
    CanSend(Frame, Option<Arc<AtomicU64>>),
    /// 주기 송신을 시작하거나 바꾼다 (같은 `key` 면 프레임 · 주기만 바꾸고 순서는 이어 간다).
    /// 화면이 멈춰도 이 스레드의 타이머로 보낸다. 보낼 때마다 `count` 를 올린다.
    Periodic {
        key: u64,
        frame: Frame,
        period: Duration,
        count: Arc<AtomicU64>,
    },
    /// 주기 송신 하나를 멈춘다.
    StopPeriodic(u64),
    Led,
    /// 고장을 건다 (가상 장치만, 시험용).
    Fault(Fault),
    /// 펌웨어 이미지를 보내고 바꿔 끼우게 한다 (`Caps::firmware_update`). 버스는 먼저 닫는다.
    /// 끝나면 보드가 다시 시작해 연결이 끊긴다 → 자동 다시 연결.
    FwUpdate {
        image: Arc<Vec<u8>>,
        name: String,
    },
}

/// 로그 한 줄의 종류. 화면이 색으로 구분한다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lvl {
    /// 보통 정보.
    Info,
    /// 진행 중인 단계 (연결 중 등).
    Step,
    /// 성공.
    Ok,
    /// 주의 (연결 끊김 등).
    Warn,
    /// 실패.
    Err,
}

/// 작업 스레드·수신 스레드 → 화면.
#[derive(Debug)]
pub enum Event {
    Log(Lvl, String),
    Connected {
        target: Target,
        caps: Caps,
        version: Option<Box<VersionResp>>,
        /// 판 2 장치 정보 (판 1 보드 · 다른 백엔드는 None).
        info: Option<Box<DevInfo>>,
    },
    Disconnected,
    CanOpened(bool),
    /// 연 뒤 장치에서 되읽은 비트 타이밍 (`Caps::timing` 장치).
    Timing(baram_can_proto::timing::Timing),
    CanFilter(Filter),
    /// 펌웨어 업데이트 진행 (`done` / `total`, Write 단계에서 바이트).
    FwProgress {
        step: FwStep,
        done: usize,
        total: usize,
    },
    /// 펌웨어 업데이트가 보드 쪽에서 끝났다 (Ok 면 보드가 다시 시작한다) 또는 실패.
    FwDone(Result<(), String>),
    /// 장치가 센 수 · 놓친 수 (`Caps::rx2`, 열려 있는 동안 1 초마다). 버스를 연 뒤로 센 값.
    Stat(baram_can_proto::rx2::Stat),
    /// 버스 상태가 바뀌었다 (`Caps::bus_state` 인 장치만). 버스를 열면 Active 부터.
    BusStatus(BusStatus),
    /// 주기 송신이 멈췄다 (채널을 닫았거나 보내기 실패). 화면은 그 줄의 켜짐을 끈다.
    PeriodicStopped(u64),
    /// 주기 송신을 누가 보내나: 장치 슬롯이면 true, PC 타이머면 false.
    PeriodicBy {
        key: u64,
        board: bool,
    },
    /// 장치가 보낸 로그 문자열.
    DeviceLog(String),
}

/// 모든 채널의 이벤트와 수신 프레임이 모이는 곳. 화면이 하나 만들어 두고, 채널을 만들 때마다 `spawn_worker` 에 준다.
/// - 상태 · 로그 같은 드문 일은 `Event` 로 화면에 (mpsc).
/// - 수신 프레임은 `Recorder` 에 바로 (화면이 멈춰도 기록은 계속되고, 시각은 읽은 순간).
#[derive(Clone)]
pub struct EventBus {
    tx: Sender<(ChId, Event)>,
    repaint: Arc<dyn Fn() + Send + Sync>,
    rec: Shared,
}

/// 이벤트 모이는 곳과, 화면이 비울 받는 쪽.
pub fn event_bus(rec: Shared, repaint: impl Fn() + Send + Sync + 'static) -> (EventBus, Receiver<(ChId, Event)>) {
    let (tx, rx) = mpsc::channel();
    (EventBus { tx, repaint: Arc::new(repaint), rec }, rx)
}

/// 채널 번호를 붙여 이벤트를 보내고 화면을 깨운다. 백엔드의 수신 스레드가 복제해서 쓴다.
#[derive(Clone)]
pub struct Emitter {
    ch: ChId,
    bus: EventBus,
}

impl Emitter {
    pub fn send(&self, e: Event) {
        self.send_quiet(e);
        self.wake();
    }
    /// 여러 개를 보낸 뒤 한 번만 깨울 때.
    pub fn send_quiet(&self, e: Event) {
        let _ = self.bus.tx.send((self.ch, e));
    }
    pub fn wake(&self) {
        (self.bus.repaint)();
    }
    /// 받은 프레임 묶음을 기록에 넣는다 (같은 시각, 잠금 한 번). 화면은 따로 `wake` 로 깨운다.
    pub fn rx(&self, frames: &[Frame]) {
        self.bus.rec.record_rx(self.ch, frames);
    }
    /// 장치가 찍은 시각(앱 시간 축으로 옮긴 것)으로 기록에 넣는다.
    pub fn rx_at(&self, frames: &[(u64, baram_can_core::log::Dir, Frame)]) {
        self.bus.rec.record_at(self.ch, frames);
    }
    /// 앱 시간 축의 지금 (µs).
    pub fn now_us(&self) -> u64 {
        self.bus.rec.now_us()
    }
    /// 보낸 프레임을 기록에 넣는다 (보낸 순간의 시각).
    pub fn tx(&self, f: &Frame) {
        let t = self.bus.rec.now_us();
        self.bus.rec.lock().record(t, self.ch, baram_can_core::log::Dir::Tx, *f);
    }
    pub fn log(&self, lvl: Lvl, s: impl Into<String>) {
        self.send(Event::Log(lvl, s.into()));
    }
    /// "<what>: OK" 또는 "<what>: <오류>".
    fn result<T>(&self, what: &str, r: &Result<T, String>) {
        match r {
            Ok(_) => self.log(Lvl::Ok, format!("{what}: OK")),
            Err(e) => self.log(Lvl::Err, format!("{what}: {e}")),
        }
    }
}

/// 백엔드가 구현하는 것. 실패는 화면 로그에 그대로 찍을 문자열로 돌려준다.
pub trait Device: Send {
    fn caps(&self) -> Caps;
    /// 연결 직후 장치 정보 (fdcan 만 있음).
    fn version(&self) -> Option<VersionResp> {
        None
    }
    /// 판 2 장치 정보.
    fn dev_info(&self) -> Option<DevInfo> {
        None
    }
    fn can_open(&mut self, opt: &OpenOpt) -> Result<(), String>;
    fn can_close(&mut self) -> Result<(), String>;
    fn can_send(&mut self, f: &Frame) -> Result<(), String>;
    fn set_filter(&mut self, _f: &Filter) -> Result<(), String> {
        Err("filter not supported".into())
    }
    fn get_filter(&mut self) -> Result<Filter, String> {
        Err("filter not supported".into())
    }
    /// 지금 들어간 비트 타이밍 (열려 있을 때, `Caps::timing` 장치).
    fn get_timing(&mut self) -> Result<baram_can_proto::timing::Timing, String> {
        Err("bit timing not supported".into())
    }
    fn led(&mut self) -> Result<(), String> {
        Err("LED not supported".into())
    }
    /// 장치 슬롯에 주기 송신을 맡긴다 (같은 key 면 데이터 · 주기만 바꾼다). 슬롯이 없거나 못 하면 Ok(false) → PC 가 보낸다.
    /// `count` 는 장치가 보낸 수로 고쳐 준다.
    fn periodic_start(
        &mut self,
        _key: u64,
        _frame: &Frame,
        _period: Duration,
        _count: &Arc<AtomicU64>,
    ) -> Result<bool, String> {
        Ok(false)
    }
    /// 장치 슬롯의 주기 송신을 멈춘다. 그 key 가 장치에 없었으면 Ok(false).
    fn periodic_stop(&mut self, _key: u64) -> Result<bool, String> {
        Ok(false)
    }
    /// 버스를 닫으면 장치가 슬롯을 모두 멈추므로 기억만 지운다.
    fn periodic_forget(&mut self) {}
    fn fault(&mut self, _f: Fault) -> Result<(), String> {
        Err("fault injection is for virtual devices only".into())
    }
    /// 펌웨어 이미지를 보내고 확인한 뒤 바꿔 끼우게 한다. `progress(단계, 한 것, 전체)`.
    /// 검사(FW_VERIFY)가 통과해야만 바꿔 끼우기를 보낸다.
    fn fw_update(
        &mut self,
        _image: &[u8],
        _name: &str,
        _progress: &mut dyn FnMut(FwStep, usize, usize),
    ) -> Result<(), String> {
        Err("firmware update not supported".into())
    }
    /// 수신 스레드를 멈추고 포트를 닫는다.
    fn close(self: Box<Self>);
}

fn connect(t: &Target, em: Emitter) -> Result<Box<dyn Device>, String> {
    match t.kind {
        Kind::Fdcan => fdcan::Fdcan::open(&t.name, em).map(|d| Box::new(d) as Box<dyn Device>),
        Kind::Slcan => slcan::open(&t.name, em),
        Kind::SocketCan => socketcan::open(&t.name, em),
        Kind::Virtual => virtual_dev::open(&t.name, em),
    }
}

/// 채널 하나의 작업 스레드를 띄운다. 돌려받은 `Sender` 를 버리면 장치를 닫고 스레드가 끝난다.
pub fn spawn_worker(bus: &EventBus, ch: ChId) -> Sender<Job> {
    let (job_tx, job_rx) = mpsc::channel::<Job>();
    let em = Emitter { ch, bus: bus.clone() };
    thread::Builder::new().name(format!("worker-{ch}")).spawn(move || worker(job_rx, em)).expect("spawn worker");
    job_tx
}

/// 주기 송신 하나.
struct Periodic {
    frame: Frame,
    period: Duration,
    next: Instant,
    count: Arc<AtomicU64>,
}

fn worker(jobs: Receiver<Job>, em: Emitter) {
    let mut dev: Option<Box<dyn Device>> = None;
    let mut periodic: HashMap<u64, Periodic> = HashMap::new();
    // 장치 슬롯이 보내는 주기 송신 (key)
    let mut board: std::collections::HashSet<u64> = Default::default();
    loop {
        // 주기 송신이 있으면 가장 가까운 송신 시각까지만 기다린다.
        let job = match periodic.values().map(|p| p.next).min() {
            None => match jobs.recv() {
                Ok(j) => Some(j),
                Err(_) => break,
            },
            Some(due) => match jobs.recv_timeout(due.saturating_duration_since(Instant::now())) {
                Ok(j) => Some(j),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            },
        };
        if let Some(job) = job {
            handle(job, &mut dev, &mut periodic, &mut board, &em);
        }
        send_due(&mut dev, &mut periodic, &em);
    }
    if let Some(d) = dev.take() {
        d.close();
    }
}

/// 때가 된 주기 송신을 보낸다. 밀렸으면(화면 · OS 가 바빴음) 몰아서 보내지 않고 다음 주기부터 맞춘다.
fn send_due(dev: &mut Option<Box<dyn Device>>, periodic: &mut HashMap<u64, Periodic>, em: &Emitter) {
    let now = Instant::now();
    let mut failed = None;
    for (key, p) in periodic.iter_mut().filter(|(_, p)| p.next <= now) {
        let Some(d) = dev.as_mut() else { break };
        match d.can_send(&p.frame) {
            Ok(()) => {
                if !d.caps().tx_confirm {
                    em.tx(&p.frame);
                }
                p.count.fetch_add(1, Ordering::Relaxed);
            }
            Err(e) => {
                em.log(Lvl::Err, format!("periodic send failed: {e}"));
                failed = Some(*key);
            }
        }
        p.next += p.period;
        if p.next < now {
            p.next = now + p.period;
        }
    }
    // 보내기가 실패하면(장치 문제) 그 주기 송신은 멈춘다. 계속 두면 매 주기 오류가 쌓인다.
    if let Some(k) = failed {
        periodic.remove(&k);
        em.send(Event::PeriodicStopped(k));
    }
    if !periodic.is_empty() {
        em.wake();
    }
}

/// 장치에 붙는다. `quiet` 면(자동 다시 연결) 실패해도 로그를 남기지 않는다 — 1 초마다 시도하니까.
fn connect_job(t: Target, quiet: bool, dev: &mut Option<Box<dyn Device>>, em: &Emitter) {
    if let Some(d) = dev.take() {
        d.close();
    }
    match connect(&t, em.clone()) {
        Ok(d) => {
            let (caps, version, info) = (d.caps(), d.version().map(Box::new), d.dev_info().map(Box::new));
            *dev = Some(d);
            em.send(Event::Connected { target: t, caps, version, info });
        }
        Err(e) => {
            if !quiet {
                em.send_quiet(Event::Log(Lvl::Err, format!("connect {} failed: {e}", t.name)));
            }
            em.send(Event::Disconnected);
        }
    }
}

/// 하드웨어 필터 하나를 건다. 보드는 표준 · 확장 ID 에 필터를 따로 두므로, 다른 쪽은 모두 받기로 되돌려
/// 늘 필터 하나만 걸려 있게 한다 (화면의 한 줄 요약과 같게). 걸린 뒤 보드에서 다시 읽어 화면에 알린다.
fn apply_filter(d: &mut Box<dyn Device>, f: &Filter, em: &Emitter) -> Result<(), String> {
    let other = if f.id_type == IdType::Ext { IdType::Std } else { IdType::Ext };
    d.set_filter(&Filter { ftype: FilterType::Mask, id_type: other, id1: 0, id2: 0 })?;
    d.set_filter(f)?;
    if let Ok(got) = d.get_filter() {
        em.send(Event::CanFilter(got));
    }
    Ok(())
}

fn handle(
    job: Job,
    dev: &mut Option<Box<dyn Device>>,
    periodic: &mut HashMap<u64, Periodic>,
    board: &mut std::collections::HashSet<u64>,
    em: &Emitter,
) {
    // 장치를 닫는 일이면 주기 송신도 모두 멈춘다 (장치 슬롯은 버스를 닫으면 장치가 멈춘다).
    if matches!(job, Job::Connect(_) | Job::Reconnect(_) | Job::Disconnect | Job::CanClose | Job::FwUpdate { .. }) {
        for k in periodic.drain().map(|(k, _)| k).chain(board.drain()) {
            em.send_quiet(Event::PeriodicStopped(k));
        }
        if let Some(d) = dev.as_mut() {
            d.periodic_forget();
        }
    }
    match job {
        Job::Connect(t) => connect_job(t, false, dev, em),
        Job::Reconnect(t) => connect_job(t, true, dev, em),
        Job::Disconnect => {
            if let Some(d) = dev.take() {
                d.close();
            }
            em.send(Event::Disconnected);
        }
        Job::Periodic { key, frame, period, count } => {
            // 장치 슬롯이 되면 장치가 보낸다 (주기가 µs 단위로 맞다). 안 되면 아래 PC 타이머로
            if let Some(d) = dev.as_mut() {
                match d.periodic_start(key, &frame, period, &count) {
                    Ok(true) => {
                        periodic.remove(&key);
                        if board.insert(key) {
                            em.send(Event::PeriodicBy { key, board: true });
                        }
                        return;
                    }
                    Ok(false) => {}
                    Err(e) => em.log(Lvl::Warn, format!("periodic on the device failed ({e}); sending from the PC")),
                }
                if board.remove(&key) {
                    let _ = d.periodic_stop(key);
                }
            }
            if !periodic.contains_key(&key) {
                em.send(Event::PeriodicBy { key, board: false });
            }
            let period = period.max(Duration::from_millis(1));
            match periodic.get_mut(&key) {
                // 실행 중에 데이터 · 주기를 바꾼다. 다음 송신 시각은 새 주기로 다시 맞춘다.
                Some(p) => {
                    if p.period != period {
                        p.next = Instant::now() + period;
                    }
                    p.frame = frame;
                    p.period = period;
                    p.count = count;
                }
                None => {
                    periodic.insert(key, Periodic { frame, period, next: Instant::now(), count });
                }
            }
        }
        Job::StopPeriodic(key) => {
            periodic.remove(&key);
            if board.remove(&key) {
                if let Some(d) = dev.as_mut() {
                    if let Err(e) = d.periodic_stop(key) {
                        em.log(Lvl::Err, format!("periodic stop: {e}"));
                    }
                }
            }
        }
        job => {
            let Some(d) = dev.as_mut() else {
                em.log(Lvl::Err, "not connected");
                return;
            };
            match job {
                Job::CanOpen(opt, filter) => {
                    let r = d.can_open(&opt);
                    em.result("CAN open", &r);
                    em.send(Event::CanOpened(r.is_ok()));
                    // 실제로 들어간 비트 타이밍 (표로 열었어도 샘플 포인트를 보이려고)
                    if r.is_ok() && d.caps().timing.is_some() {
                        match d.get_timing() {
                            Ok(t) => em.send(Event::Timing(t)),
                            Err(e) => em.log(Lvl::Warn, format!("bit timing: {e}")),
                        }
                    }
                    // 저장된 필터를 연 뒤에 보낸다 (화면에 보이는 필터 = 보드에 걸린 필터)
                    if let (true, true, Some(f)) = (r.is_ok(), d.caps().hw_filter, filter) {
                        if let Err(e) = apply_filter(d, &f, em) {
                            em.log(Lvl::Err, format!("filter: {e}"));
                        }
                    }
                }
                Job::CanClose => {
                    let r = d.can_close();
                    em.result("CAN close", &r);
                    em.send(Event::CanOpened(false));
                }
                Job::CanSetFilter(f) => {
                    let r = apply_filter(d, &f, em);
                    em.result("set filter", &r);
                }
                Job::CanSend(f, count) => match d.can_send(&f) {
                    Ok(()) => {
                        // 송신 확인 장치는 나간 뒤 TX 레코드로 기록된다
                        if !d.caps().tx_confirm {
                            em.tx(&f);
                        }
                        if let Some(c) = count {
                            c.fetch_add(1, Ordering::Relaxed);
                        }
                        em.wake();
                    }
                    Err(e) => em.log(Lvl::Err, format!("send failed: {e}")),
                },
                Job::Led => {
                    let r = d.led();
                    em.result("LED", &r);
                }
                Job::Fault(f) => {
                    let r = d.fault(f);
                    em.result(&format!("fault {f:?}"), &r);
                }
                Job::FwUpdate { image, name } => {
                    // 버스를 닫고 보낸다 (받는 프레임이 USB 를 차지하지 않게)
                    let _ = d.can_close();
                    em.send(Event::CanOpened(false));
                    em.log(Lvl::Step, format!("firmware update: {name} ({} bytes)", image.len()));
                    let mut last = std::time::Instant::now();
                    let r = d.fw_update(&image, &name, &mut |step, done, total| {
                        // 진행은 50 ms 에 한 번까지 (쓰기마다 보내면 화면이 바쁘다)
                        if done == 0 || done >= total || last.elapsed() >= Duration::from_millis(50) {
                            last = std::time::Instant::now();
                            em.send(Event::FwProgress { step, done, total });
                        }
                    });
                    match &r {
                        Ok(()) => em.log(Lvl::Ok, "firmware sent and verified; the board restarts to install it"),
                        Err(e) => em.log(Lvl::Err, format!("firmware update failed: {e}")),
                    }
                    em.send(Event::FwDone(r));
                }
                Job::Connect(_) | Job::Reconnect(_) | Job::Disconnect | Job::Periodic { .. } | Job::StopPeriodic(_) => {
                    unreachable!()
                }
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    //! 보드 흉내(`tools/fake_fdcan.py`) 두 개로 채널 두 개를 동시에 돌려 본다.
    //! python3 와 pty 가 있어야 해서 기본으로는 건너뛴다:
    //! `cargo test -p baram-can-studio -- --ignored`

    use super::*;
    use baram_can_proto::can::{FrameFormat, IdType};
    use std::io::{BufRead, BufReader};
    use std::process::{Child, ChildStdout, Command, Stdio};
    use std::time::{Duration, Instant};

    struct Fake {
        child: Child,
        _out: BufReader<ChildStdout>,
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    /// 보드 흉내를 띄우고 pty 경로를 받는다.
    fn fake() -> (Fake, String) {
        fake_with_rate(0)
    }

    /// `rate` 가 0 이 아니면 CAN 이 열린 동안 초당 그만큼 카운터 프레임(ID 0x200)을 보낸다.
    fn fake_with_rate(rate: u32) -> (Fake, String) {
        fake_opts(rate, false)
    }

    /// `v2` 면 프로토콜 판 2 보드처럼 (DEV_INFO · RX2).
    fn fake_opts(rate: u32, v2: bool) -> (Fake, String) {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/fake_fdcan.py");
        let mut child = Command::new("python3")
            .arg(script)
            .env("FAKE_FDCAN_RATE", rate.to_string())
            .env("FAKE_FDCAN_V2", if v2 { "1" } else { "0" })
            .stdout(Stdio::piped())
            .spawn()
            .expect("python3");
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut path = String::new();
        out.read_line(&mut path).unwrap();
        (Fake { child, _out: out }, path.trim().to_string())
    }

    /// `want` 이 모두 참이 될 때까지 이벤트를 받는다. 받은 것은 전부 돌려준다.
    fn wait(
        rx: &Receiver<(ChId, Event)>,
        n: usize,
        mut hit: impl FnMut(&(ChId, Event)) -> Option<usize>,
    ) -> Vec<(ChId, Event)> {
        let mut seen = vec![false; n];
        let mut all = Vec::new();
        let end = Instant::now() + Duration::from_secs(5);
        while !seen.iter().all(|s| *s) {
            let left = end.saturating_duration_since(Instant::now());
            let ev = rx.recv_timeout(left).unwrap_or_else(|_| panic!("timeout, seen {seen:?}, got {all:?}"));
            if let Some(i) = hit(&ev) {
                seen[i] = true;
            }
            all.push(ev);
        }
        all
    }

    #[test]
    #[ignore = "python3 와 pty 가 필요하다"]
    fn two_channels_at_once() {
        let rec = Shared::new(10_000);
        let (bus, rx) = event_bus(rec.clone(), || {});
        let (_f1, p1) = fake();
        let (_f2, p2) = fake();
        let chans = [(1, spawn_worker(&bus, 1), p1), (2, spawn_worker(&bus, 2), p2)];
        for (_, jobs, port) in &chans {
            jobs.send(Job::Connect(Target { kind: Kind::Fdcan, name: port.clone(), desc: String::new() })).unwrap();
        }
        wait(&rx, 2, |(ch, e)| matches!(e, Event::Connected { .. }).then(|| *ch as usize - 1));

        let opt = crate::settings::ChCfg { mode: 2, ..Default::default() }.open_opt(); // LOOPBACK
        for (_, jobs, _) in &chans {
            jobs.send(Job::CanOpen(opt, None)).unwrap();
        }
        wait(&rx, 2, |(ch, e)| matches!(e, Event::CanOpened(true)).then(|| *ch as usize - 1));

        // 채널 1 은 0x111, 채널 2 는 0x222 를 보낸다. 에코가 보낸 채널 번호로만 돌아와야 한다.
        for (ch, jobs, _) in &chans {
            let id = 0x111 * *ch as u32;
            let f = Frame::new(id, IdType::Std, FrameFormat::Classic, &[*ch, 2, 3]).unwrap();
            jobs.send(Job::CanSend(f, None)).unwrap();
        }
        // 수신은 이벤트가 아니라 기록(Recorder)에 바로 들어간다.
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            let r = rec.lock();
            // 보낸 것(TX)도 기록되므로 받은 것(RX)만 본다.
            let echoed = |ch: u8| {
                r.msgs
                    .iter()
                    .any(|e| e.dir == baram_can_core::log::Dir::Rx && e.ch == ch && e.frame.id == 0x111 * ch as u32)
            };
            if echoed(1) && echoed(2) {
                for e in r.msgs.iter() {
                    assert!(
                        e.frame.id == 0x100 || e.frame.id == 0x111 * e.ch as u32,
                        "ch {} got {:X}",
                        e.ch,
                        e.frame.id
                    );
                }
                break;
            }
            drop(r);
            assert!(Instant::now() < end, "echo timeout");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// 고부하: 장치 둘이 각각 초당 RATE 개를 보낸다. 빠진 프레임이 없는지(카운터가 이어지는지)와 처리량을 본다.
    /// 처리량은 가짜 장치(python)의 송출 속도에도 묶이므로 최소 기준만 둔다.
    #[test]
    #[ignore = "python3 와 pty 가 필요하다"]
    fn two_channels_flood() {
        // 바꿔 보려면: BARAM_FLOOD_RATE=80000 cargo test -p baram-can-studio --release -- --ignored --nocapture flood
        let rate: u32 = std::env::var("BARAM_FLOOD_RATE").ok().and_then(|v| v.parse().ok()).unwrap_or(20_000);
        const SECS: u64 = 3;
        let rec = Shared::new(1_000_000);
        let (bus, rx) = event_bus(rec.clone(), || {});
        let (_f1, p1) = fake_with_rate(rate);
        let (_f2, p2) = fake_with_rate(rate);
        let chans = [(1u8, spawn_worker(&bus, 1), p1), (2u8, spawn_worker(&bus, 2), p2)];
        for (_, jobs, port) in &chans {
            jobs.send(Job::Connect(Target { kind: Kind::Fdcan, name: port.clone(), desc: String::new() })).unwrap();
        }
        wait(&rx, 2, |(ch, e)| matches!(e, Event::Connected { .. }).then(|| *ch as usize - 1));
        let opt = crate::settings::ChCfg::default().open_opt();
        for (_, jobs, _) in &chans {
            jobs.send(Job::CanOpen(opt, None)).unwrap();
        }
        wait(&rx, 2, |(ch, e)| matches!(e, Event::CanOpened(true)).then(|| *ch as usize - 1));
        let t0 = Instant::now();
        std::thread::sleep(Duration::from_secs(SECS));
        let elapsed = t0.elapsed().as_secs_f64();

        let r = rec.lock();
        for ch in [1u8, 2] {
            let counters: Vec<u32> = r
                .msgs
                .iter()
                .filter(|e| e.ch == ch && e.frame.id == 0x200)
                .map(|e| u32::from_le_bytes(e.frame.payload()[..4].try_into().unwrap()))
                .collect();
            let n = counters.len();
            let gaps = counters.windows(2).filter(|w| w[1] != w[0] + 1).count();
            let per_sec = n as f64 / elapsed;
            eprintln!("ch {ch}: {n} frames in {elapsed:.2} s = {per_sec:.0}/s, gaps {gaps}");
            assert_eq!(gaps, 0, "ch {ch}: frames missing");
            assert!(per_sec > rate as f64 * 0.5, "ch {ch}: too slow ({per_sec:.0}/s)");
        }
    }

    /// 주기 송신: 10 ms 로 1 초 → 약 100 개. 보낸 수 = 기록된 TX 줄 수, 루프백 에코도 온다.
    /// 멈추면 더 안 나가고, 채널을 닫으면 PeriodicStopped 가 온다.
    #[test]
    #[ignore = "python3 와 pty 가 필요하다"]
    fn periodic_send() {
        use baram_can_core::log::Dir;
        let rec = Shared::new(100_000);
        let (bus, rx) = event_bus(rec.clone(), || {});
        let (_f, port) = fake();
        let jobs = spawn_worker(&bus, 1);
        jobs.send(Job::Connect(Target { kind: Kind::Fdcan, name: port, desc: String::new() })).unwrap();
        wait(&rx, 1, |(_, e)| matches!(e, Event::Connected { .. }).then_some(0));
        let opt = crate::settings::ChCfg { mode: 2, ..Default::default() }.open_opt(); // LOOPBACK
        jobs.send(Job::CanOpen(opt, None)).unwrap();
        wait(&rx, 1, |(_, e)| matches!(e, Event::CanOpened(true)).then_some(0));

        let count = Arc::new(AtomicU64::new(0));
        let frame = Frame::new(0x321, IdType::Std, FrameFormat::Classic, &[1, 2, 3]).unwrap();
        let period = Duration::from_millis(10);
        jobs.send(Job::Periodic { key: 7, frame, period, count: count.clone() }).unwrap();
        std::thread::sleep(Duration::from_millis(1000));
        jobs.send(Job::StopPeriodic(7)).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let sent = count.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(count.load(Ordering::Relaxed), sent, "still sending after stop");

        let r = rec.lock();
        let tx = r.msgs.iter().filter(|e| e.dir == Dir::Tx && e.frame.id == 0x321).count() as u64;
        let echo = r.msgs.iter().filter(|e| e.dir == Dir::Rx && e.frame.id == 0x321).count() as u64;
        drop(r);
        eprintln!("periodic 10 ms for 1 s: sent {sent}, tx rows {tx}, echoes {echo}");
        assert!((90..=105).contains(&sent), "sent {sent}");
        assert_eq!(tx, sent);
        assert!(echo >= sent - 2, "echo {echo} of {sent}");

        jobs.send(Job::Periodic { key: 8, frame, period, count }).unwrap();
        jobs.send(Job::CanClose).unwrap();
        wait(&rx, 1, |(_, e)| matches!(e, Event::PeriodicStopped(8)).then_some(0));
    }

    /// 정밀 수신(RX2): 판 2 보드 흉내가 초당 20000 개를 µs 시각 묶음으로 보낸다. 빠진 것이 없고,
    /// 기록의 시각 간격이 보드가 찍은 그대로 50 µs 이고(PC 가 받은 시각이 아니라), CAN_STAT 이 온다.
    #[test]
    #[ignore = "python3 와 pty 가 필요하다"]
    fn rx2_board_timestamps() {
        const RATE: u32 = 20_000;
        let rec = Shared::new(1_000_000);
        let (bus, rx) = event_bus(rec.clone(), || {});
        let (_f, port) = fake_opts(RATE, true);
        let jobs = spawn_worker(&bus, 1);
        jobs.send(Job::Connect(Target { kind: Kind::Fdcan, name: port, desc: String::new() })).unwrap();
        let got = wait(&rx, 1, |(_, e)| matches!(e, Event::Connected { .. }).then_some(0));
        let caps = got.iter().find_map(|(_, e)| match e {
            Event::Connected { caps, .. } => Some(*caps),
            _ => None,
        });
        assert!(caps.is_some_and(|c| c.rx2 && c.open_flags), "{caps:?}");
        jobs.send(Job::CanOpen(crate::settings::ChCfg::default().open_opt(), None)).unwrap();
        wait(&rx, 1, |(_, e)| matches!(e, Event::CanOpened(true)).then_some(0));
        std::thread::sleep(Duration::from_millis(2500));
        let stat = std::iter::from_fn(|| rx.try_recv().ok()).find_map(|(_, e)| match e {
            Event::Stat(s) => Some(s),
            _ => None,
        });
        assert!(stat.is_some(), "CAN_STAT");

        let r = rec.lock();
        let rows: Vec<(u64, u32)> = r
            .msgs
            .iter()
            .filter(|e| e.frame.id == 0x200)
            .map(|e| (e.t_us, u32::from_le_bytes(e.frame.payload()[..4].try_into().unwrap())))
            .collect();
        drop(r);
        let gaps = rows.windows(2).filter(|w| w[1].1 != w[0].1 + 1).count();
        let dts: Vec<u64> = rows.windows(2).map(|w| w[1].0 - w[0].0).collect();
        let exact = dts.iter().filter(|&&d| d == 50).count();
        eprintln!("rx2: {} frames, gaps {gaps}, Δt == 50 µs: {exact} / {}", rows.len(), dts.len());
        assert!(rows.len() > RATE as usize, "too few: {}", rows.len());
        assert_eq!(gaps, 0, "frames missing");
        // 시각은 보드가 찍은 n / rate. 앱 시간 축 기준을 고칠 때(더 짧은 지연을 찾을 때)만 조금 어긋난다
        assert!(exact * 100 >= dts.len() * 98, "Δt: {exact} of {} are 50 µs", dts.len());
    }

    /// 보드 주기 송신(B1): 판 2 보드 흉내에서 주기 송신이 장치 슬롯으로 가고(PeriodicBy board), TX 줄이 보드가 정한
    /// 시각 그대로 정확히 10 ms 간격이며, 개수가 오르고, 멈추면 더 안 나간다. 버스를 닫으면 슬롯 줄도 멈춤 알림.
    #[test]
    #[ignore = "python3 와 pty 가 필요하다"]
    fn board_periodic() {
        use baram_can_core::log::Dir;
        let rec = Shared::new(100_000);
        let (bus, rx) = event_bus(rec.clone(), || {});
        let (_f, port) = fake_opts(0, true);
        let jobs = spawn_worker(&bus, 1);
        jobs.send(Job::Connect(Target { kind: Kind::Fdcan, name: port, desc: String::new() })).unwrap();
        let got = wait(&rx, 1, |(_, e)| matches!(e, Event::Connected { .. }).then_some(0));
        let slots = got.iter().find_map(|(_, e)| match e {
            Event::Connected { caps, .. } => Some(caps.periodic_slots),
            _ => None,
        });
        assert_eq!(slots, Some(8));
        let opt = crate::settings::ChCfg { mode: 2, ..Default::default() }.open_opt(); // LOOPBACK
        jobs.send(Job::CanOpen(opt, None)).unwrap();
        wait(&rx, 1, |(_, e)| matches!(e, Event::CanOpened(true)).then_some(0));

        let count = Arc::new(AtomicU64::new(0));
        let frame = Frame::new(0x321, IdType::Std, FrameFormat::Classic, &[1, 2, 3]).unwrap();
        jobs.send(Job::Periodic { key: 9, frame, period: Duration::from_millis(10), count: count.clone() }).unwrap();
        wait(&rx, 1, |(_, e)| matches!(e, Event::PeriodicBy { key: 9, board: true }).then_some(0));
        std::thread::sleep(Duration::from_millis(1000));
        jobs.send(Job::StopPeriodic(9)).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let sent = count.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(200));

        let r = rec.lock();
        let tx: Vec<u64> = r.msgs.iter().filter(|e| e.dir == Dir::Tx && e.frame.id == 0x321).map(|e| e.t_us).collect();
        let echo = r.msgs.iter().filter(|e| e.dir == Dir::Rx && e.frame.id == 0x321).count();
        drop(r);
        let dts: Vec<u64> = tx.windows(2).map(|w| w[1] - w[0]).collect();
        let exact = dts.iter().filter(|&&d| d == 10_000).count();
        eprintln!(
            "board periodic: count {sent}, tx rows {}, echoes {echo}, Δt == 10 ms: {exact} / {}",
            tx.len(),
            dts.len()
        );
        assert!((90..=110).contains(&tx.len()), "tx rows {}", tx.len());
        assert!(exact * 100 >= dts.len() * 95, "Δt not exact");
        assert!(sent >= tx.len() as u64 - 2, "count {sent} vs rows {}", tx.len());
        assert_eq!(count.load(Ordering::Relaxed), sent, "still sending after stop");
        assert!(echo + 2 >= tx.len(), "loopback echoes {echo}");

        // 장치 슬롯에서 도는 줄은 버스를 닫으면 PeriodicStopped
        jobs.send(Job::Periodic {
            key: 10,
            frame,
            period: Duration::from_millis(5),
            count: Arc::new(AtomicU64::new(0)),
        })
        .unwrap();
        wait(&rx, 1, |(_, e)| matches!(e, Event::PeriodicBy { key: 10, board: true }).then_some(0));
        jobs.send(Job::CanClose).unwrap();
        wait(&rx, 1, |(_, e)| matches!(e, Event::PeriodicStopped(10)).then_some(0));
    }

    /// 송신 확인(A4): 판 2 보드 흉내를 RX2 로 열면 PC 가 보낸 프레임은 앱이 아니라 장치의 TX 레코드로만 한 번씩 찍히고,
    /// 슬롯과 같은 ID 를 PC 가 보내도 그 슬롯의 개수는 늘지 않는다 (슬롯 번호로 가린다).
    #[test]
    #[ignore = "python3 와 pty 가 필요하다"]
    fn tx_confirm() {
        use baram_can_core::log::Dir;
        let rec = Shared::new(100_000);
        let (bus, rx) = event_bus(rec.clone(), || {});
        let (_f, port) = fake_opts(0, true);
        let jobs = spawn_worker(&bus, 1);
        jobs.send(Job::Connect(Target { kind: Kind::Fdcan, name: port, desc: String::new() })).unwrap();
        let got = wait(&rx, 1, |(_, e)| matches!(e, Event::Connected { .. }).then_some(0));
        let confirm = got.iter().find_map(|(_, e)| match e {
            Event::Connected { caps, .. } => Some(caps.tx_confirm),
            _ => None,
        });
        assert_eq!(confirm, Some(true));
        jobs.send(Job::CanOpen(crate::settings::ChCfg::default().open_opt(), None)).unwrap(); // NORMAL
        wait(&rx, 1, |(_, e)| matches!(e, Event::CanOpened(true)).then_some(0));

        // 슬롯: 0x321 을 20 ms 마다, 같은 ID 를 PC 가 10 번
        let slot_count = Arc::new(AtomicU64::new(0));
        let frame = Frame::new(0x321, IdType::Std, FrameFormat::Classic, &[1]).unwrap();
        jobs.send(Job::Periodic { key: 1, frame, period: Duration::from_millis(20), count: slot_count.clone() })
            .unwrap();
        wait(&rx, 1, |(_, e)| matches!(e, Event::PeriodicBy { key: 1, board: true }).then_some(0));
        let pc = Frame::new(0x321, IdType::Std, FrameFormat::Classic, &[2]).unwrap();
        for _ in 0..10 {
            jobs.send(Job::CanSend(pc, None)).unwrap();
        }
        std::thread::sleep(Duration::from_millis(500));
        jobs.send(Job::StopPeriodic(1)).unwrap();
        std::thread::sleep(Duration::from_millis(200));

        let r = rec.lock();
        let pc_rows = r.msgs.iter().filter(|e| e.dir == Dir::Tx && e.frame.payload() == [2]).count();
        let slot_rows = r.msgs.iter().filter(|e| e.dir == Dir::Tx && e.frame.payload() == [1]).count() as u64;
        drop(r);
        eprintln!(
            "tx confirm: pc rows {pc_rows}, slot rows {slot_rows}, slot count {}",
            slot_count.load(Ordering::Relaxed)
        );
        assert_eq!(pc_rows, 10, "PC sends recorded once each, by the device");
        // 멈춘 바로 뒤 들어온 마지막 레코드는 줄만 남고 개수에는 안 들어갈 수 있다 (슬롯 기록을 먼저 지움). PC 의 10 개가
        // 섞였다면 개수가 줄보다 많아진다
        let n = slot_count.load(Ordering::Relaxed);
        assert!(n <= slot_rows && slot_rows - n <= 1, "slot count {n} vs slot rows {slot_rows}");
    }

    /// 비트 타이밍(B2): 판 2 보드 흉내가 범위를 알리고, 표로 열면 표 값(1M 87.5 % · data 5M 68.75 %)을,
    /// 직접 정해 열면 앱이 계산한 값을 그대로 되읽는다.
    #[test]
    #[ignore = "python3 와 pty 가 필요하다"]
    fn bit_timing() {
        use baram_can_proto::timing::{Phase, Tdc};
        let rec = Shared::new(1000);
        let (bus, rx) = event_bus(rec, || {});
        let (_f, port) = fake_opts(0, true);
        let jobs = spawn_worker(&bus, 1);
        jobs.send(Job::Connect(Target { kind: Kind::Fdcan, name: port, desc: String::new() })).unwrap();
        let got = wait(&rx, 1, |(_, e)| matches!(e, Event::Connected { .. }).then_some(0));
        let tc = got
            .iter()
            .find_map(|(_, e)| match e {
                Event::Connected { caps, .. } => caps.timing,
                _ => None,
            })
            .expect("timing const");
        assert_eq!((tc.clock, tc.nominal.tseg1_max, tc.data.brp_max), (80_000_000, 256, 32));
        let timing_of = |rx: &mpsc::Receiver<(ChId, Event)>| {
            let got = wait(rx, 1, |(_, e)| matches!(e, Event::Timing(_)).then_some(0));
            got.iter().find_map(|(_, e)| if let Event::Timing(t) = e { Some(*t) } else { None }).unwrap()
        };

        // 표로 (1M · 5M)
        let cfg = crate::settings::ChCfg::default();
        assert_eq!(cfg.timing(Some(&tc)), Ok(None), "table rates need no timing");
        jobs.send(Job::CanOpen(cfg.open_opt(), None)).unwrap();
        let t = timing_of(&rx);
        assert_eq!(t.nominal, Phase { brp: 5, seg1: 13, seg2: 2, sjw: 2 });
        assert_eq!((t.nominal.sample_point(), t.data.sample_point(), t.data.bitrate(tc.clock)), (875, 688, 5_000_000));
        assert_eq!(t.tdc, Tdc::Manual { offset: 10, filter: 0 });

        // 직접: 800K 자동 · data 2M 80 %
        jobs.send(Job::CanClose).unwrap();
        let cfg = crate::settings::ChCfg { nominal_bps: 800_000, data: 5, data_sp: 800, ..Default::default() };
        let want = cfg.timing(Some(&tc)).unwrap().unwrap();
        jobs.send(Job::CanOpen(OpenOpt { timing: Some(want), ..cfg.open_opt() }, None)).unwrap();
        let t = timing_of(&rx);
        assert_eq!((t.nominal, t.data), (want.nominal, want.data));
        assert_eq!(
            (t.nominal.bitrate(tc.clock), t.data.bitrate(tc.clock), t.data.sample_point()),
            (800_000, 2_000_000, 800)
        );
        eprintln!("bit timing: table {:?}, custom {t:?}", Phase { brp: 5, seg1: 13, seg2: 2, sjw: 2 });

        // 범위를 넘는 값은 장치가 거절 (앱 계산을 거치지 않은 값)
        jobs.send(Job::CanClose).unwrap();
        let bad = baram_can_proto::timing::Timing { nominal: Phase { brp: 600, seg1: 13, seg2: 2, sjw: 2 }, ..want };
        jobs.send(Job::CanOpen(OpenOpt { timing: Some(bad), ..cfg.open_opt() }, None)).unwrap();
        wait(&rx, 1, |(_, e)| matches!(e, Event::CanOpened(false)).then_some(0));
    }

    /// 펌웨어 업데이트: 보드 흉내가 받아 두고 CRC 를 검사한 뒤 판이 바뀐다 (다시 붙으면 새 판).
    /// 망가진 이미지(CRC 틀림)는 보드 흉내가 아니라 PC 가 다르게 계산하게 할 수 없으므로, 판 바뀜만 본다.
    #[test]
    #[ignore = "python3 와 pty 가 필요하다"]
    fn firmware_update() {
        let rec = Shared::new(1000);
        let (bus, rx) = event_bus(rec, || {});
        let (_f, port) = fake();
        let jobs = spawn_worker(&bus, 1);
        let target = Target { kind: Kind::Fdcan, name: port, desc: String::new() };
        jobs.send(Job::Connect(target.clone())).unwrap();
        wait(&rx, 1, |(_, e)| matches!(e, Event::Connected { .. }).then_some(0));

        // 80 KB 이미지: 오프셋 1024 에 판 정보
        let mut img = vec![0x5Au8; 80 * 1024 + 123];
        img[1024..1096].fill(0);
        img[1024..1028].copy_from_slice(&baram_can_proto::boot::VERSION_MAGIC.to_le_bytes());
        img[1028..1037].copy_from_slice(b"V251205R1");
        img[1060..1076].copy_from_slice(b"STM32G4-FDCAN-FW");
        let t0 = Instant::now();
        jobs.send(Job::FwUpdate { image: Arc::new(img), name: "fw.bin".into() }).unwrap();
        let mut steps = Vec::new();
        let end = Instant::now() + Duration::from_secs(30);
        let done = loop {
            match rx.recv_timeout(end.saturating_duration_since(Instant::now())).expect("fw events") {
                (_, Event::FwProgress { step, .. }) if steps.last() != Some(&step) => steps.push(step),
                (_, Event::FwDone(r)) => break r,
                _ => {}
            }
        };
        eprintln!("firmware update took {:.2} s, steps {steps:?}", t0.elapsed().as_secs_f64());
        assert_eq!(done, Ok(()));
        assert_eq!(steps, FwStep::ALL.to_vec());

        // 다시 붙으면 새 판
        jobs.send(Job::Connect(target)).unwrap();
        let got = wait(&rx, 1, |(_, e)| matches!(e, Event::Connected { .. }).then_some(0));
        let ver = got.iter().rev().find_map(|(_, e)| match e {
            Event::Connected { version, .. } => version.as_ref().map(|v| v.firm.version_str().to_string()),
            _ => None,
        });
        assert_eq!(ver.as_deref(), Some("V251205R1"));
    }

    /// 버스 부하: 초당 2000 개 · 8 바이트 표준 프레임 · 1 Mbit/s → 프레임당 약 111 ~ 130 비트 → 22 ~ 26 %.
    #[test]
    #[ignore = "python3 와 pty 가 필요하다"]
    fn bus_load_from_flood() {
        let rec = Shared::new(100_000);
        let (bus, rx) = event_bus(rec.clone(), || {});
        let (_f, port) = fake_with_rate(2000);
        let jobs = spawn_worker(&bus, 1);
        jobs.send(Job::Connect(Target { kind: Kind::Fdcan, name: port, desc: String::new() })).unwrap();
        wait(&rx, 1, |(_, e)| matches!(e, Event::Connected { .. }).then_some(0));
        rec.lock().set_bus(1, Some((1_000_000, 1_000_000)));
        jobs.send(Job::CanOpen(crate::settings::ChCfg::default().open_opt(), None)).unwrap();
        wait(&rx, 1, |(_, e)| matches!(e, Event::CanOpened(true)).then_some(0));
        std::thread::sleep(Duration::from_millis(2500));
        let now = rec.now_us();
        let (pct, fps) = rec.lock().bus.get_mut(&1).unwrap().meter.now(now);
        eprintln!("bus load {pct:.1} %, {fps:.0} frames/s");
        assert!((1800.0..2200.0).contains(&fps), "fps {fps}");
        assert!((21.0..27.0).contains(&pct), "load {pct}");
    }
}
