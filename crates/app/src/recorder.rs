//! 송수신 기록. 장치들의 수신 스레드가 직접 넣고, 화면은 보이는 줄만 읽는다.
//!
//! 예전에는 프레임마다 `Event` 를 화면에 보내고 화면이 꺼낼 때 기록했다. 그러면
//! - 시각이 "화면이 꺼낸 때" 라서 한 화면 주기(≈16 ms) 안의 프레임이 같은 시각이 되고,
//! - 창이 가려져 화면이 멈추면 이벤트가 쌓였다.
//!
//! 지금은 수신 스레드가 읽은 묶음마다 시각을 찍어 여기에 바로 넣는다. 잠금은 묶음마다 한 번.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use baram_can_core::busload::{frame_time_ns, LoadMeter};
use baram_can_core::log::{Dir, MsgLog};
use baram_can_core::stats::IdStats;
use baram_can_proto::can::Frame;

use crate::backend::ChId;

pub struct Recorder {
    pub msgs: MsgLog,
    pub stats: IdStats,
    /// 일시정지 중에는 표에 넣지 않고 개수만 센다.
    pub paused: bool,
    /// 열린 채널의 버스 부하. 채널을 열 때 비트레이트와 함께 만든다 (`set_bus`).
    pub bus: HashMap<ChId, Bus>,
}

/// 채널 하나의 버스 부하 측정.
pub struct Bus {
    pub nominal_bps: u32,
    pub data_bps: u32,
    pub meter: LoadMeter,
}

impl Recorder {
    /// 프레임 하나. 시각은 `Clock::now_us` 로 찍은 것.
    pub fn record(&mut self, t_us: u64, ch: ChId, dir: Dir, f: Frame) {
        // 부하는 일시정지와 상관없이 센다 (버스에서는 계속 일어나고 있으므로).
        if let Some(b) = self.bus.get_mut(&ch) {
            b.meter.add(t_us, frame_time_ns(&f, b.nominal_bps, b.data_bps));
        }
        if self.paused {
            self.msgs.count_only(dir);
            return;
        }
        let dt = self.stats.update(t_us, ch, dir, &f);
        self.msgs.push(t_us, ch, dir, f, dt);
    }

    pub fn clear(&mut self) {
        self.msgs.clear();
        self.stats.clear();
        for b in self.bus.values_mut() {
            b.meter.reset();
        }
    }

    /// 채널을 열었을 때 (비트레이트를 알아야 비트 수를 시간으로 바꾼다). `None` 이면 닫힘.
    pub fn set_bus(&mut self, ch: ChId, rates: Option<(u32, u32)>) {
        match rates {
            Some((nominal_bps, data_bps)) => {
                self.bus.insert(ch, Bus { nominal_bps, data_bps, meter: LoadMeter::new() });
            }
            None => {
                self.bus.remove(&ch);
            }
        }
    }
}

/// 여러 스레드가 같이 쓰는 기록과 시계.
#[derive(Clone)]
pub struct Shared {
    rec: Arc<Mutex<Recorder>>,
    epoch: Instant,
}

impl Shared {
    pub fn new(cap: usize) -> Self {
        let rec = Recorder { msgs: MsgLog::new(cap), stats: IdStats::new(), paused: false, bus: HashMap::new() };
        Self { rec: Arc::new(Mutex::new(rec)), epoch: Instant::now() }
    }

    /// 앱이 시작한 뒤 µs. 모든 장치가 같은 기준을 쓴다.
    pub fn now_us(&self) -> u64 {
        self.epoch.elapsed().as_micros() as u64
    }

    /// 잠근다. 다른 스레드가 패닉으로 잠금을 버렸어도 기록은 계속 쓴다.
    pub fn lock(&self) -> MutexGuard<'_, Recorder> {
        self.rec.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 수신 묶음 하나를 같은 시각으로 넣는다 (잠금 한 번).
    pub fn record_rx(&self, ch: ChId, frames: &[Frame]) {
        if frames.is_empty() {
            return;
        }
        let t = self.now_us();
        let mut r = self.lock();
        for f in frames {
            r.record(t, ch, Dir::Rx, *f);
        }
    }
}
