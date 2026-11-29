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
//! 스레드 구조 (baram-ecat 과 같은 틀). 장치(채널) 하나마다 작업 스레드 하나:
//! - 화면(egui): 채널마다 `Job` 을 보내고, 모든 채널의 `(ChId, Event)` 를 한 곳에서 받아 그린다.
//!   블로킹 I/O 를 하지 않는다.
//! - 작업 스레드 (채널마다): `Job` 을 하나씩 처리한다. 응답을 기다리는 명령은 여기서 기다린다.
//!   한 장치가 응답을 기다리는 동안 다른 장치는 막히지 않는다. `Job` 보내는 쪽을 버리면 장치를 닫고 끝난다.
//! - 수신 스레드: 백엔드가 직접 띄운다. 받은 것을 `Event` 로 화면에 보낸다.

pub mod fdcan;
pub mod slcan;
pub mod socketcan;

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;

use baram_can_proto::boot::VersionResp;

use crate::recorder::Shared;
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
// firmware_update 는 다음 단계에서 쓴다.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Caps {
    pub fd: bool,
    pub hw_filter: bool,
    pub modes: bool,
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
    },
    Disconnected,
    CanOpened(bool),
    CanFilter(Filter),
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

/// 채널 하나의 작업 스레드를 띄운다. 돌려받은 `Sender` 를 버리면 장치를 닫고 스레드가 끝난다.
pub fn spawn_worker(bus: &EventBus, ch: ChId) -> Sender<Job> {
    let (job_tx, job_rx) = mpsc::channel::<Job>();
    let em = Emitter { ch, bus: bus.clone() };
    thread::Builder::new().name(format!("worker-{ch}")).spawn(move || worker(job_rx, em)).expect("spawn worker");
    job_tx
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
                    Err(e) => {
                        em.send_quiet(Event::Log(Lvl::Err, format!("connect {} failed: {e}", t.name)));
                        em.send(Event::Disconnected);
                    }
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
                    em.log(Lvl::Err, "not connected");
                    continue;
                };
                match job {
                    Job::CanOpen(opt) => {
                        let r = d.can_open(&opt);
                        em.result("CAN open", &r);
                        em.send(Event::CanOpened(r.is_ok()));
                        if r.is_ok() && d.caps().hw_filter {
                            if let Ok(f) = d.get_filter() {
                                em.send(Event::CanFilter(f));
                            }
                        }
                    }
                    Job::CanClose => {
                        let r = d.can_close();
                        em.result("CAN close", &r);
                        em.send(Event::CanOpened(false));
                    }
                    Job::CanSetFilter(f) => {
                        let r = d.set_filter(&f);
                        em.result("set filter", &r);
                    }
                    Job::CanGetFilter => match d.get_filter() {
                        Ok(f) => em.send(Event::CanFilter(f)),
                        Err(e) => em.log(Lvl::Err, format!("get filter: {e}")),
                    },
                    Job::CanSend(f) => {
                        if let Err(e) = d.can_send(&f) {
                            em.log(Lvl::Err, format!("send failed: {e}"));
                        }
                    }
                    Job::Led => {
                        let r = d.led();
                        em.result("LED", &r);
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
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/fake_fdcan.py");
        let mut child = Command::new("python3")
            .arg(script)
            .env("FAKE_FDCAN_RATE", rate.to_string())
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
            jobs.send(Job::CanOpen(opt)).unwrap();
        }
        wait(&rx, 2, |(ch, e)| matches!(e, Event::CanOpened(true)).then(|| *ch as usize - 1));

        // 채널 1 은 0x111, 채널 2 는 0x222 를 보낸다. 에코가 보낸 채널 번호로만 돌아와야 한다.
        for (ch, jobs, _) in &chans {
            let id = 0x111 * *ch as u32;
            let f = Frame::new(id, IdType::Std, FrameFormat::Classic, &[*ch, 2, 3]).unwrap();
            jobs.send(Job::CanSend(f)).unwrap();
        }
        // 수신은 이벤트가 아니라 기록(Recorder)에 바로 들어간다.
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            let r = rec.lock();
            let echoed = |ch: u8| r.msgs.iter().any(|e| e.ch == ch && e.frame.id == 0x111 * ch as u32);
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
            jobs.send(Job::CanOpen(opt)).unwrap();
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
}
