//! 송수신 기록. 장치들의 수신 스레드가 직접 넣고, 화면은 보이는 줄만 읽는다.
//!
//! 예전에는 프레임마다 `Event` 를 화면에 보내고 화면이 꺼낼 때 기록했다. 그러면
//! - 시각이 "화면이 꺼낸 때" 라서 한 화면 주기(≈16 ms) 안의 프레임이 같은 시각이 되고,
//! - 창이 가려져 화면이 멈추면 이벤트가 쌓였다.
//!
//! 지금은 수신 스레드가 읽은 묶음마다 시각을 찍어 여기에 바로 넣는다. 잠금은 묶음마다 한 번.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use baram_can_core::busload::{frame_time_ns, LoadMeter};
use baram_can_core::capfilter::CapFilter;
use baram_can_core::log::{Dir, MsgLog};
use baram_can_core::logfile::{Format, LogWriter};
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
    /// 채널 번호 → 이름 (파일에 쓸 때). 화면의 이름표와 같게 앱이 맞춘다.
    pub names: HashMap<ChId, String>,
    /// 디스크로 바로 기록 중이면.
    pub logger: Option<FileLogger>,
    /// 기록을 지우거나 파일로 바꿀 때마다 올린다. 기록을 따라 만드는 것(그래프)이 처음부터 다시 만들 때를 안다.
    pub generation: u64,
    /// 마지막으로 넣은 시각. 기록은 시각 순이어야 하므로(찾기 · 리플레이가 이분 탐색) 이보다 앞선 시각은 이것으로 올린다.
    /// 보드 시각(RX2)을 쓰는 장치가 늦게 도착한 묶음을 넣거나, PC 시각으로 찍은 TX 줄 뒤에 그보다 앞선 수신이 올 때 (1 ms 안쪽).
    last_t: u64,
    /// 기록 필터 (켜져 있을 때만). 걸리면 기록 · 파일 · ID 통계에 넣지 않는다 (버스 부하는 거르기 전 기준).
    pub filter: Option<CapFilter>,
    /// 필터로 버린 수 (채널마다, 필터를 바꾸거나 기록을 지우면 0 부터).
    pub dropped: HashMap<ChId, u64>,
}

/// 받는 대로 파일에 쓴다 (기록 링 버퍼와 별개, 일시정지와 무관).
pub struct FileLogger {
    w: BufWriter<File>,
    lw: LogWriter,
    pub path: PathBuf,
    pub lines: u64,
    /// 쓰다가 난 오류. 나면 더 쓰지 않는다 (화면이 보고 멈춘다).
    pub error: Option<String>,
}

impl FileLogger {
    fn write(&mut self, s: &str) {
        if self.error.is_none() {
            if let Err(e) = self.w.write_all(s.as_bytes()) {
                self.error = Some(e.to_string());
            }
        }
    }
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
        let t_us = t_us.max(self.last_t);
        self.last_t = t_us;
        // 부하 · 디스크 기록은 일시정지와 상관없이 (버스에서는 계속 일어나고 있으므로).
        // 표시 줄(오류 · 놓친 수)은 버스에 나간 프레임이 아니므로 부하 · 초당 프레임 수에 넣지 않는다
        if let Some(b) = self.bus.get_mut(&ch).filter(|_| dir.is_frame()) {
            b.meter.add(t_us, frame_time_ns(&f, b.nominal_bps, b.data_bps));
        }
        // 기록 필터: 프레임만 (오류 · 놓친 수 표시 줄은 늘 남긴다)
        if let Some(flt) = self.filter.as_ref().filter(|_| dir.is_frame()) {
            let name = self.names.get(&ch).map_or("?", String::as_str);
            if !flt.pass(name, &f) {
                *self.dropped.entry(ch).or_default() += 1;
                return;
            }
        }
        if let Some(l) = &mut self.logger {
            let name = self.names.get(&ch).map_or("?", String::as_str);
            let s = l.lw.line(t_us, name, dir, &f);
            l.write(&s);
            l.lines += 1;
        }
        if self.paused {
            self.msgs.count_only(dir);
            return;
        }
        let dt = self.stats.update(t_us, ch, dir, &f);
        self.msgs.push(t_us, ch, dir, f, dt);
    }

    pub fn clear(&mut self) {
        self.generation += 1;
        self.last_t = 0;
        self.msgs.clear();
        self.stats.clear();
        self.dropped.clear();
        for b in self.bus.values_mut() {
            b.meter.reset();
        }
    }

    /// 파일에서 읽은 기록으로 바꾼다 (리플레이 시험의 기준). 라이브 수신이 섞이지 않게 일시정지한다.
    /// 시각은 파일의 첫 프레임이 0. 채널 이름 → 번호는 `ids` 로.
    #[cfg(test)]
    pub fn import(&mut self, rows: &[baram_can_core::logfile::Row], ids: &HashMap<String, ChId>) {
        self.clear();
        for r in rows {
            let ch = ids.get(&r.ch).copied().unwrap_or(0);
            let dt = self.stats.update(r.t_us, ch, r.dir, &r.frame);
            self.msgs.push(r.t_us, ch, r.dir, r.frame, dt);
        }
        self.paused = true;
    }

    /// 쓰던 것을 비우고 디스크에 내린다 (화면이 1 초마다). 오류가 있으면 돌려준다.
    pub fn flush_logger(&mut self) -> Option<String> {
        let l = self.logger.as_mut()?;
        if let Err(e) = l.w.flush() {
            l.error.get_or_insert(e.to_string());
        }
        l.error.clone()
    }

    /// 디스크 기록을 끝낸다 (ASC 는 끝 줄을 쓴다). (경로, 줄 수, 오류)
    pub fn stop_logging(&mut self) -> Option<(PathBuf, u64, Option<String>)> {
        let mut l = self.logger.take()?;
        let footer = l.lw.footer();
        l.write(&footer);
        if let Err(e) = l.w.flush() {
            l.error.get_or_insert(e.to_string());
        }
        Some((l.path, l.lines, l.error))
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
    /// `epoch` 순간의 유닉스 시각 (µs). 파일에 벽시계 시각을 쓸 때.
    epoch_unix_us: u64,
}

impl Shared {
    pub fn new(cap: usize) -> Self {
        let rec = Recorder {
            msgs: MsgLog::new(cap),
            stats: IdStats::new(),
            paused: false,
            bus: HashMap::new(),
            names: HashMap::new(),
            logger: None,
            generation: 0,
            last_t: 0,
            filter: None,
            dropped: HashMap::new(),
        };
        let epoch_unix_us = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros() as u64);
        Self { rec: Arc::new(Mutex::new(rec)), epoch: Instant::now(), epoch_unix_us }
    }

    /// 앱 기준 시각 `t_us` 의 유닉스 시각 (µs).
    pub fn unix_us(&self, t_us: u64) -> u64 {
        self.epoch_unix_us + t_us
    }

    /// 디스크로 바로 기록을 시작한다 (지금부터 받는 것). 형식은 확장자로.
    pub fn start_logging(&self, path: &Path, fmt: Format) -> Result<(), String> {
        let file = File::create(path).map_err(|e| e.to_string())?;
        let now = self.now_us();
        let lw = LogWriter::new(fmt, now, self.unix_us(now));
        let mut l = FileLogger { w: BufWriter::new(file), lw, path: path.to_path_buf(), lines: 0, error: None };
        let header = l.lw.header();
        l.write(&header);
        if let Some(e) = l.error.take() {
            return Err(e);
        }
        self.lock().logger = Some(l);
        Ok(())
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
    /// 장치가 찍은 시각으로 넣는다 (RX2: 프레임 시작 시각을 앱 시간 축으로 옮긴 것, 장치가 보낸 것은 TX). 잠금 한 번.
    pub fn record_at(&self, ch: ChId, frames: &[(u64, Dir, Frame)]) {
        let mut r = self.lock();
        for (t, d, f) in frames {
            r.record(*t, ch, *d, *f);
        }
    }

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

#[cfg(test)]
mod tests {
    use super::*;
    use baram_can_core::logfile::parse;
    use baram_can_proto::can::{FrameFormat, IdType};

    /// 세 형식 모두: 디스크로 기록 → 멈춤 → 다시 읽으면 같은 프레임 (candump 은 방향이 없어 Rx).
    #[test]
    fn record_to_file_round_trip() {
        for (fmt, ext) in [(Format::Csv, "csv"), (Format::Candump, "log"), (Format::Asc, "asc")] {
            let path = std::env::temp_dir().join(format!("baram-can-rec-{}-{ext}.{ext}", std::process::id()));
            let sh = Shared::new(1000);
            sh.lock().names.insert(1, "CAN1".into());
            sh.lock().names.insert(2, "CAN2".into());
            sh.start_logging(&path, fmt).unwrap();
            let frames = [
                (1, Dir::Rx, Frame::new(0x123, IdType::Std, FrameFormat::Classic, &[1, 2, 3]).unwrap()),
                (2, Dir::Tx, Frame::new(0x1ABCDEF, IdType::Ext, FrameFormat::FdBrs, &[9; 20]).unwrap()),
            ];
            {
                let mut r = sh.lock();
                r.paused = true; // 일시정지 중에도 파일에는 쓴다
                                 // 시각은 기록을 시작한 뒤로 (기록 파일은 시작 순간을 0 으로 쓰고 그 앞은 0 으로 자른다.
                                 // 고정 시각 1 ms 를 쓰면 시험 스레드가 늦게 돌 때 시작이 그보다 늦어 간격이 어긋났다)
                let t0 = sh.now_us() + 1_000;
                for (i, (ch, dir, f)) in frames.iter().enumerate() {
                    r.record(t0 + i as u64 * 500, *ch, *dir, *f);
                }
            }
            let (p, n, err) = sh.lock().stop_logging().unwrap();
            assert_eq!((p.as_path(), n, err), (path.as_path(), 2, None));
            let text = std::fs::read_to_string(&path).unwrap();
            std::fs::remove_file(&path).ok();
            if fmt == Format::Asc {
                assert!(text.ends_with("End TriggerBlock\n"), "{text}");
            }
            let (rows, skipped) = parse(fmt, &text);
            assert_eq!(skipped, 0, "{fmt:?}\n{text}");
            assert_eq!(rows.len(), 2, "{fmt:?}");
            for (r, (ch, dir, f)) in rows.iter().zip(&frames) {
                assert_eq!(r.frame, *f, "{fmt:?}");
                assert_eq!(r.ch, format!("CAN{ch}"), "{fmt:?}");
                let want = if fmt == Format::Candump { Dir::Rx } else { *dir };
                assert_eq!(r.dir, want, "{fmt:?}");
            }
            assert_eq!(rows[1].t_us - rows[0].t_us, 500, "{fmt:?}");
        }
    }

    /// 표시 줄(오류 · 놓친 수)은 버스 부하 · 초당 프레임 수에 들어가지 않는다.
    #[test]
    fn marker_rows_not_in_load() {
        let sh = Shared::new(1000);
        let mut r = sh.lock();
        r.set_bus(1, Some((1_000_000, 0)));
        let e = baram_can_core::log::ErrInfo { kind: 3, phase: 0, tec: 128, rec: 0 }.frame();
        for i in 0..2000u64 {
            r.record(i * 1000, 1, Dir::Err, e);
        }
        r.record(2_000_000, 1, Dir::Lost, baram_can_core::log::lost_frame(5));
        assert_eq!(r.bus.get_mut(&1).unwrap().meter.now(2_500_000), (0.0, 0.0));
    }

    /// 기록 필터: 걸린 프레임은 기록 · ID 통계에 없고 채널마다 버린 수로 센다. 버스 부하 · 표시 줄은 그대로.
    #[test]
    fn capture_filter() {
        use baram_can_proto::can::{FrameFormat, IdType};
        let sh = Shared::new(1000);
        let mut r = sh.lock();
        r.names.insert(1, "CAN1".into());
        r.names.insert(2, "CAN2".into());
        r.set_bus(1, Some((500_000, 500_000)));
        r.filter = Some(CapFilter::parse("CAN1:100-1FF").unwrap());
        let f = |id| Frame::new(id, IdType::Std, FrameFormat::Classic, &[1]).unwrap();
        for (i, id) in [0x100u32, 0x200, 0x1FF, 0x7DF].iter().enumerate() {
            r.record(i as u64 * 1000, 1, Dir::Rx, f(*id));
            r.record(i as u64 * 1000, 2, Dir::Rx, f(*id));
        }
        r.record(5000, 1, Dir::Err, baram_can_core::log::ErrInfo { kind: 3, phase: 0, tec: 8, rec: 0 }.frame());
        // CAN1: 100 · 1FF + 오류 줄, CAN2: 4 개 모두
        assert_eq!(r.msgs.len(), 2 + 1 + 4);
        assert_eq!(r.dropped.get(&1), Some(&2));
        assert_eq!(r.dropped.get(&2), None);
        assert_eq!(r.stats.len(), 4 + 2, "ID stats only for kept frames");
        r.clear();
        assert!(r.dropped.is_empty());
    }
}
