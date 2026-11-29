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
//!
//! 스레드 구조 (baram-ecat 과 같은 틀):
//! - 화면(egui): `Job` 을 보내고 `Event` 를 그린다. 블로킹 I/O 를 하지 않는다.
//! - 작업 스레드: `Job` 을 하나씩 처리한다. 응답을 기다리는 명령은 여기서 기다린다.
//! - 수신 스레드: 백엔드가 직접 띄운다. 받은 것을 `Event` 로 화면에 보낸다.

pub mod fdcan;
pub mod slcan;
pub mod socketcan;

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;

use baram_can_proto::boot::VersionResp;
use baram_can_proto::can::{Filter, Frame, OpenOpt};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Kind {
    Fdcan,
    Slcan,
    SocketCan,
}

impl Kind {
    pub const fn label(self) -> &'static str {
        match self {
            Kind::Fdcan => "stm32g4-fdcan",
            Kind::Slcan => "slcan",
            Kind::SocketCan => "SocketCAN",
        }
    }
}

/// 백엔드가 할 수 있는 일. 화면은 이것만 보고 기능을 켠다.
// rs485 · firmware_update 는 다음 단계(탭)에서 쓴다.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Caps {
    pub fd: bool,
    pub hw_filter: bool,
    pub modes: bool,
    pub rs485: bool,
    pub firmware_update: bool,
    pub led: bool,
}

/// 연결할 대상 하나 (장치 목록의 한 줄).
#[derive(Debug, Clone)]
pub struct Target {
    pub kind: Kind,
    /// 시리얼 포트 경로 또는 인터페이스 이름 (can0).
    pub name: String,
    pub desc: String,
}

/// 모든 백엔드의 장치 목록.
pub fn scan(only_fdcan: bool) -> Vec<Target> {
    let mut v = fdcan::scan(only_fdcan);
    // 시험용: USB 가 아닌 포트(pty, 가상 시리얼)를 fdcan 으로 붙인다. 예) BARAM_CAN_PORT=/dev/pts/3
    if let Some(p) = std::env::var("BARAM_CAN_PORT").ok().filter(|p| !p.trim().is_empty()) {
        v.push(Target { kind: Kind::Fdcan, name: p, desc: "BARAM_CAN_PORT".into() });
    }
    if !only_fdcan {
        v.extend(slcan::scan());
        v.extend(socketcan::scan());
    }
    v
}

/// 화면 → 작업 스레드.
#[derive(Debug)]
pub enum Job {
    Connect(Target),
    Disconnect,
    CanOpen(OpenOpt),
    CanClose,
    CanSetFilter(Filter),
    CanGetFilter,
    /// 응답을 기다리지 않는다.
    CanSend(Frame),
    Led,
}

/// 작업 스레드·수신 스레드 → 화면.
#[derive(Debug)]
pub enum Event {
    Log(String),
    Connected {
        target: Target,
        caps: Caps,
        version: Option<Box<VersionResp>>,
    },
    Disconnected,
    CanOpened(bool),
    CanFilter(Filter),
    CanRx(Frame),
    /// 장치가 보낸 로그 문자열.
    DeviceLog(String),
    Rs485Rx(Vec<u8>),
}

/// 이벤트를 보내고 화면을 깨운다. 백엔드의 수신 스레드가 복제해서 쓴다.
#[derive(Clone)]
pub struct Emitter {
    tx: Sender<Event>,
    repaint: Arc<dyn Fn() + Send + Sync>,
}

impl Emitter {
    pub fn send(&self, e: Event) {
        let _ = self.tx.send(e);
        (self.repaint)();
    }
    /// 여러 개를 보낸 뒤 한 번만 깨울 때.
    pub fn send_quiet(&self, e: Event) {
        let _ = self.tx.send(e);
    }
    pub fn wake(&self) {
        (self.repaint)();
    }
    pub fn log(&self, s: impl Into<String>) {
        self.send(Event::Log(s.into()));
    }
}

/// 백엔드가 구현하는 것. 실패는 화면 로그에 그대로 찍을 문자열로 돌려준다.
pub trait Device: Send {
    fn caps(&self) -> Caps;
    /// 연결 직후 장치 정보 (fdcan 만 있음).
    fn version(&self) -> Option<VersionResp> {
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
    fn led(&mut self) -> Result<(), String> {
        Err("LED not supported".into())
    }
    /// 수신 스레드를 멈추고 포트를 닫는다.
    fn close(self: Box<Self>);
}

fn connect(t: &Target, em: Emitter) -> Result<Box<dyn Device>, String> {
    match t.kind {
        Kind::Fdcan => fdcan::Fdcan::open(&t.name, em).map(|d| Box::new(d) as Box<dyn Device>),
        Kind::Slcan => slcan::open(&t.name, em),
        Kind::SocketCan => socketcan::open(&t.name, em),
    }
}

/// 작업 스레드를 띄운다.
pub fn spawn_worker(repaint: impl Fn() + Send + Sync + 'static) -> (Sender<Job>, Receiver<Event>) {
    let (job_tx, job_rx) = mpsc::channel::<Job>();
    let (ev_tx, ev_rx) = mpsc::channel::<Event>();
    let em = Emitter { tx: ev_tx, repaint: Arc::new(repaint) };
    thread::Builder::new().name("worker".into()).spawn(move || worker(job_rx, em)).expect("spawn worker");
    (job_tx, ev_rx)
}

fn worker(jobs: Receiver<Job>, em: Emitter) {
    let mut dev: Option<Box<dyn Device>> = None;
    for job in jobs {
        match job {
            Job::Connect(t) => {
                if let Some(d) = dev.take() {
                    d.close();
                }
                match connect(&t, em.clone()) {
                    Ok(d) => {
                        let (caps, version) = (d.caps(), d.version().map(Box::new));
                        dev = Some(d);
                        em.send(Event::Connected { target: t, caps, version });
                    }
                    Err(e) => em.log(format!("connect {} failed: {e}", t.name)),
                }
            }
            Job::Disconnect => {
                if let Some(d) = dev.take() {
                    d.close();
                }
                em.send(Event::Disconnected);
            }
            job => {
                let Some(d) = dev.as_mut() else {
                    em.log("not connected");
                    continue;
                };
                match job {
                    Job::CanOpen(opt) => {
                        let r = d.can_open(&opt);
                        em.log(format!("CAN open: {}", ok_or(&r)));
                        em.send(Event::CanOpened(r.is_ok()));
                        if r.is_ok() && d.caps().hw_filter {
                            if let Ok(f) = d.get_filter() {
                                em.send(Event::CanFilter(f));
                            }
                        }
                    }
                    Job::CanClose => {
                        let r = d.can_close();
                        em.log(format!("CAN close: {}", ok_or(&r)));
                        em.send(Event::CanOpened(false));
                    }
                    Job::CanSetFilter(f) => {
                        let r = d.set_filter(&f);
                        em.log(format!("set filter: {}", ok_or(&r)));
                    }
                    Job::CanGetFilter => match d.get_filter() {
                        Ok(f) => em.send(Event::CanFilter(f)),
                        Err(e) => em.log(format!("get filter: {e}")),
                    },
                    Job::CanSend(f) => {
                        if let Err(e) = d.can_send(&f) {
                            em.log(format!("send failed: {e}"));
                        }
                    }
                    Job::Led => {
                        let r = d.led();
                        em.log(format!("LED: {}", ok_or(&r)));
                    }
                    Job::Connect(_) | Job::Disconnect => unreachable!(),
                }
            }
        }
    }
    if let Some(d) = dev.take() {
        d.close();
    }
}

fn ok_or<T>(r: &Result<T, String>) -> String {
    match r {
        Ok(_) => "OK".into(),
        Err(e) => e.clone(),
    }
}
