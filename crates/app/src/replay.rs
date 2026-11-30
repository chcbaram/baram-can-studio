//! 리플레이: 기록 파일을 시간 축으로 다시 본다.
//!
//! 파일의 프레임을 모두 들고 있고, 커서 시각까지의 프레임만 기록(`Recorder`)에 들어 있게 맞춘다.
//! 그래서 트레이스 · By ID · 신호 창 · 그래프가 라이브 수신과 같은 길로 "그 시각의 모습" 을 보인다.
//! 진행바를 끌면 매 화면마다 커서를 옮긴다 (영상 편집기의 스크럽).
//!
//! - 앞으로: 커서까지의 프레임을 덧붙인다 (라이브 수신과 같다).
//! - 뒤로: 기록 끝을 잘라 내고(`MsgLog::rewind`), ID 통계는 가까운 체크포인트에서 다시 센다.
//!   체크포인트는 `CP` 프레임마다라서 뒤로 가는 비용은 늘 `CP` 개 이하. 기록을 따라 만드는 것들
//!   (필터 캐시 · 그래프)은 "검사한 순번 > 다음 순번" 을 보고 잘린 만큼 버린다.
//! - 링 버퍼 앞보다 더 뒤로 가면(파일이 Max rows 보다 길 때) 그 구간을 다시 채운다 (드물다).
//!
//! 진행바는 휠로 확대한다 (`view`): 긴 파일에서 짧은 구간을 세밀하게 끈다. 밑그림은 보이는 구간을
//! 픽셀 열마다 이진 탐색으로 센다 (열 수 × log n, 확대해도 거칠어지지 않는다).

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use baram_can_core::log::Dir;
use baram_can_core::logfile::Row;
use baram_can_core::stats::IdStats;
use baram_can_proto::can::Frame;

use crate::backend::ChId;
use crate::recorder::Recorder;

/// ID 통계 체크포인트 간격 (프레임).
const CP: usize = 16_384;
/// 진행바를 가장 크게 확대했을 때 보이는 구간 (µs).
pub const MIN_VIEW_US: u64 = 1_000;
/// 고를 수 있는 재생 속도.
pub const SPEEDS: [f64; 7] = [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0];

struct Item {
    t_us: u64,
    ch: ChId,
    dir: Dir,
    frame: Frame,
}

pub struct Replay {
    pub path: PathBuf,
    items: Vec<Item>,
    /// `cps[k]` = 프레임 `k × CP` 개를 센 뒤의 ID 통계.
    cps: Vec<IdStats>,
    /// 첫 프레임의 기록 순번. 프레임 `i` 의 순번은 `base + i`.
    base: u64,
    /// 기록에 들어 있는 프레임 수 (= 커서 시각 이하인 프레임 수).
    pos: usize,
    /// 커서 시각 (µs, 파일 첫 프레임이 0).
    pub cur_us: u64,
    pub playing: bool,
    pub speed: f64,
    pub looping: bool,
    /// 재생 중 시계: (그 순간, 그때의 커서).
    clock: Option<(Instant, u64)>,
    /// 진행바가 보이는 구간 [a, b] (µs). `None` 이면 파일 전체.
    pub view: Option<(u64, u64)>,
    /// 마지막으로 구간을 맞춘 커서 시각. 커서가 움직였을 때만 구간이 따라간다
    /// (휠 · 띠로 구간을 옮겨 커서가 밖에 있어도 되돌리지 않게).
    followed: u64,
    /// 진행바를 끄는 중 (그래프가 커서를 따라가게).
    pub scrubbing: bool,
}

impl Replay {
    /// 파일에서 읽은 줄로 만들고, 기록을 비운 뒤 커서를 끝에 둔다 (파일 전체가 보인다).
    pub fn new(path: PathBuf, rows: Vec<Row>, ids: &HashMap<String, ChId>, rec: &mut Recorder) -> Self {
        let mut items: Vec<Item> = rows
            .into_iter()
            .map(|r| Item { t_us: r.t_us, ch: ids.get(&r.ch).copied().unwrap_or(0), dir: r.dir, frame: r.frame })
            .collect();
        // 시간 순이어야 커서로 찾을 수 있다 (같은 시각은 파일 순서 그대로)
        items.sort_by_key(|i| i.t_us);
        let mut cps = Vec::with_capacity(items.len() / CP + 1);
        let mut st = IdStats::new();
        for (i, it) in items.iter().enumerate() {
            if i % CP == 0 {
                cps.push(st.clone());
            }
            st.update(it.t_us, it.ch, it.dir, &it.frame);
        }
        if items.is_empty() {
            cps.push(st);
        }
        let end = items.last().map_or(0, |i| i.t_us);
        rec.clear();
        rec.paused = true; // 라이브 수신이 섞이지 않게
        let base = rec.msgs.next_seq();
        let mut r = Self {
            path,
            items,
            cps,
            base,
            pos: 0,
            cur_us: 0,
            playing: false,
            speed: 1.0,
            looping: false,
            clock: None,
            view: None,
            followed: 0,
            scrubbing: false,
        };
        r.seek(rec, end);
        r
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// 마지막 프레임 시각 (µs).
    pub fn end_us(&self) -> u64 {
        self.items.last().map_or(0, |i| i.t_us)
    }

    /// 커서까지 들어간 프레임 수.
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// 진행바가 보이는 구간 [a, b] (µs).
    pub fn view_range(&self) -> (u64, u64) {
        self.view.unwrap_or((0, self.end_us()))
    }

    /// `at` 시각을 제자리에 두고 보이는 구간을 `factor` 배로 (1 보다 작으면 확대). 전체보다 넓어지면 전체.
    pub fn zoom(&mut self, at: u64, factor: f64) {
        let end = self.end_us();
        let (a, b) = self.view_range();
        let span = (b - a).max(1) as f64;
        let new = (span * factor).max(MIN_VIEW_US as f64);
        if new >= end as f64 {
            self.view = None;
            return;
        }
        let at = at.clamp(a, b);
        let left = (at - a) as f64 / span * new;
        let na = (at as f64 - left).max(0.0) as u64;
        self.set_view(na, new as u64);
    }

    /// 보이는 구간을 `d` µs 만큼 옮긴다 (확대했을 때만).
    pub fn pan(&mut self, d: i64) {
        if let Some((a, b)) = self.view {
            self.set_view(a.saturating_add_signed(d), b - a);
        }
    }

    /// 재생 · 이동으로 커서가 보이는 구간 밖으로 나가면 커서가 보이게 구간을 넘긴다.
    /// 커서가 지난번 뒤로 움직이지 않았으면 그대로 둔다.
    pub fn follow_cursor(&mut self) {
        if self.cur_us == self.followed {
            return;
        }
        self.followed = self.cur_us;
        let Some((a, b)) = self.view else { return };
        let span = b - a;
        if self.cur_us > b {
            self.set_view(self.cur_us, span);
        } else if self.cur_us < a {
            self.set_view(self.cur_us.saturating_sub(span), span);
        }
    }

    /// 시작 `a`, 폭 `span` 으로 두되 파일 안에 들게 민다.
    fn set_view(&mut self, a: u64, span: u64) {
        let end = self.end_us();
        let a = a.min(end.saturating_sub(span));
        self.view = Some((a, a + span));
    }

    /// [a, b] 를 `cols` 칸으로 나눠 칸마다 프레임 수 (마지막 칸은 b 를 포함).
    pub fn counts(&self, a: u64, b: u64, cols: usize) -> Vec<u32> {
        let span = (b.saturating_sub(a)) as u128;
        let edge = |k: usize| {
            let t = a + (span * k as u128 / cols.max(1) as u128) as u64;
            if k == cols {
                self.items.partition_point(|i| i.t_us <= b)
            } else {
                self.items.partition_point(|i| i.t_us < t)
            }
        };
        let mut prev = edge(0);
        (1..=cols)
            .map(|k| {
                let e = edge(k);
                let n = (e - prev) as u32;
                prev = e;
                n
            })
            .collect()
    }

    /// 커서를 `t_us` 로 옮기고 기록을 맞춘다.
    pub fn seek(&mut self, rec: &mut Recorder, t_us: u64) {
        let t_us = t_us.min(self.end_us());
        self.cur_us = t_us;
        if self.clock.is_some() {
            self.clock = Some((Instant::now(), t_us));
        }
        let target = self.items.partition_point(|i| i.t_us <= t_us);
        if target > self.pos {
            for it in &self.items[self.pos..target] {
                let dt = rec.stats.update(it.t_us, it.ch, it.dir, &it.frame);
                rec.msgs.push(it.t_us, it.ch, it.dir, it.frame, dt);
            }
        } else if target < self.pos {
            let seq = self.base + target as u64;
            if seq >= rec.msgs.first_seq() || target == 0 {
                rec.msgs.rewind(seq);
            } else {
                // 링 버퍼 앞보다 뒤: 커서 앞의 Max rows 만큼을 다시 채운다
                let start = target.saturating_sub(rec.msgs.capacity());
                let rx = self.items[..start].iter().filter(|i| i.dir == Dir::Rx).count() as u64;
                rec.msgs.reset(self.base + start as u64, rx, start as u64 - rx);
                self.fill(rec, start, target);
                rec.generation += 1; // 앞부분이 바뀌었으니 처음부터 다시 (드문 경우)
            }
            let k = target / CP;
            rec.stats = self.cps[k].clone();
            for it in &self.items[k * CP..target] {
                rec.stats.update(it.t_us, it.ch, it.dir, &it.frame);
            }
        }
        self.pos = target;
    }

    /// `[from, to)` 프레임을 기록에 넣는다. Δt 는 그 앞의 통계로 (이미 맞춰진 통계를 건드리지 않게 따로 센다).
    fn fill(&self, rec: &mut Recorder, from: usize, to: usize) {
        let k = from / CP;
        let mut st = self.cps[k].clone();
        for it in &self.items[k * CP..from] {
            st.update(it.t_us, it.ch, it.dir, &it.frame);
        }
        for it in &self.items[from..to] {
            let dt = st.update(it.t_us, it.ch, it.dir, &it.frame);
            rec.msgs.push(it.t_us, it.ch, it.dir, it.frame, dt);
        }
    }

    /// 프레임 하나 앞 · 뒤로 (그 프레임의 시각으로).
    pub fn step(&mut self, rec: &mut Recorder, forward: bool) {
        let t = if forward {
            self.items.get(self.pos).map(|i| i.t_us)
        } else {
            // 지금 마지막으로 보이는 프레임 바로 앞 시각
            self.pos.checked_sub(1).and_then(|p| {
                let last = self.items[p].t_us;
                let q = self.items[..p].partition_point(|i| i.t_us < last);
                q.checked_sub(1).map(|q| self.items[q].t_us)
            })
        };
        if let Some(t) = t {
            self.seek(rec, t);
        }
    }

    pub fn set_speed(&mut self, speed: f64) {
        self.speed = speed;
        if self.clock.is_some() {
            self.clock = Some((Instant::now(), self.cur_us));
        }
    }

    pub fn play(&mut self, on: bool) {
        if on && self.cur_us >= self.end_us() {
            self.cur_us = 0; // 끝에서 누르면 처음부터
        }
        self.playing = on;
        self.clock = on.then(|| (Instant::now(), self.cur_us));
    }

    /// 재생 중이면 시계만큼 커서를 옮긴다 (매 화면). 끝에 닿으면 멈추거나 처음으로.
    pub fn tick(&mut self, rec: &mut Recorder) {
        let Some((t0, c0)) = self.clock else { return };
        let mut t = c0 + (t0.elapsed().as_secs_f64() * self.speed * 1e6) as u64;
        if t >= self.end_us() {
            if self.looping && self.end_us() > 0 {
                self.seek(rec, 0);
                self.clock = Some((Instant::now(), 0));
                return;
            }
            t = self.end_us();
            self.playing = false;
            self.clock = None;
        }
        // seek 가 시계를 다시 맞추지 않게 잠시 떼어 둔다
        let clock = self.clock.take();
        self.seek(rec, t);
        self.clock = clock;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorder::Shared;
    use baram_can_proto::can::{FrameFormat, IdType};

    fn rows(n: usize) -> Vec<Row> {
        (0..n)
            .map(|i| Row {
                t_us: i as u64 * 1000,
                ch: "CAN1".into(),
                dir: if i % 3 == 0 { Dir::Tx } else { Dir::Rx },
                frame: Frame::new(0x100 + (i % 5) as u32, IdType::Std, FrameFormat::Classic, &[i as u8]).unwrap(),
            })
            .collect()
    }

    /// 이리저리 옮겨도 기록 · 통계가 처음부터 그 시각까지 넣은 것과 같다.
    #[test]
    fn seek_matches_fresh_import() {
        let ids = HashMap::from([("CAN1".to_string(), 1u8)]);
        for cap in [100_000, 7_000] {
            let sh = Shared::new(cap);
            let mut r = sh.lock();
            let n = CP * 2 + 500;
            let mut rp = Replay::new("x".into(), rows(n), &ids, &mut r);
            assert_eq!(rp.pos(), n);
            for t in [5_000_000u64, 20_000, 0, 40_000_000, 33_333_333, 1_500, 1_000_000_000] {
                rp.seek(&mut r, t);
                let want = Shared::new(cap);
                let mut w = want.lock();
                let k = rows(n).into_iter().filter(|x| x.t_us <= t).count();
                w.import(&rows(n)[..k], &ids);
                assert_eq!(rp.pos(), k, "t={t}");
                assert_eq!(r.msgs.len(), w.msgs.len(), "t={t} cap={cap}");
                let a: Vec<_> = r.msgs.iter().map(|e| (e.t_us, e.dt_us, e.frame.data[0])).collect();
                let b: Vec<_> = w.msgs.iter().map(|e| (e.t_us, e.dt_us, e.frame.data[0])).collect();
                assert_eq!(a, b, "t={t} cap={cap}");
                assert_eq!(r.msgs.rx_count(), w.msgs.rx_count(), "t={t}");
                let sa: Vec<_> = r.stats.iter().map(|(k, s)| (*k, s.count, s.last_us, s.cycle_us)).collect();
                let sb: Vec<_> = w.stats.iter().map(|(k, s)| (*k, s.count, s.last_us, s.cycle_us)).collect();
                assert_eq!(sa, sb, "t={t}");
                // 순번이 이어진다 (기록의 마지막 순번 = base + pos - 1)
                if k > 0 {
                    assert_eq!(r.msgs.next_seq(), rp.base + k as u64);
                }
            }
        }
    }

    #[test]
    fn step_and_play_to_end() {
        let ids = HashMap::from([("CAN1".to_string(), 1u8)]);
        let sh = Shared::new(1000);
        let mut r = sh.lock();
        let mut rp = Replay::new("x".into(), rows(10), &ids, &mut r);
        rp.seek(&mut r, 3_000);
        assert_eq!(rp.pos(), 4);
        rp.step(&mut r, true);
        assert_eq!((rp.pos(), rp.cur_us), (5, 4_000));
        rp.step(&mut r, false);
        rp.step(&mut r, false);
        assert_eq!((rp.pos(), rp.cur_us), (3, 2_000));
        rp.speed = 1e6; // 바로 끝까지
        rp.play(true);
        std::thread::sleep(std::time::Duration::from_millis(2));
        rp.tick(&mut r);
        assert!(!rp.playing);
        assert_eq!(rp.pos(), 10);
        assert_eq!(r.msgs.len(), 10);
    }

    /// 휠 확대: 마우스 시각은 제자리, 끝까지 줄이면 전체, 밑그림 칸을 더하면 구간의 프레임 수.
    #[test]
    fn zoom_pan_and_counts() {
        let ids = HashMap::from([("CAN1".to_string(), 1u8)]);
        let sh = Shared::new(1000);
        let mut r = sh.lock();
        let mut rp = Replay::new("x".into(), rows(101), &ids, &mut r); // 0 … 100 ms
        assert_eq!(rp.view_range(), (0, 100_000));
        rp.zoom(25_000, 0.5);
        assert_eq!(rp.view_range(), (12_500, 62_500)); // 25 ms 가 1/4 자리 그대로
        rp.pan(-1_000_000);
        assert_eq!(rp.view_range(), (0, 50_000)); // 처음보다 앞으로는 안 간다
        rp.pan(1_000_000);
        assert_eq!(rp.view_range(), (50_000, 100_000));
        rp.zoom(60_000, 0.000_001);
        assert_eq!(rp.view_range().1 - rp.view_range().0, MIN_VIEW_US);
        rp.zoom(60_000, 1e9);
        assert_eq!(rp.view, None);

        let c = rp.counts(0, 100_000, 7);
        assert_eq!(c.iter().sum::<u32>(), 101);
        let c = rp.counts(10_000, 19_000, 3); // 10 … 19 ms: 10 개
        assert_eq!(c, vec![3, 3, 4]);

        rp.zoom(0, 0.1); // 0 … 10 ms
        rp.seek(&mut r, 55_000);
        rp.follow_cursor();
        assert_eq!(rp.view_range(), (55_000, 65_000));
        rp.seek(&mut r, 3_000);
        rp.follow_cursor();
        assert_eq!(rp.view_range(), (0, 10_000));
        // 구간만 옮기면(커서는 그대로) 커서 쪽으로 되돌아가지 않는다
        rp.pan(50_000);
        rp.follow_cursor();
        assert_eq!(rp.view_range(), (50_000, 60_000));
    }
}

/// 큰 기록에서 진행바를 끄는 비용 (release 로: `cargo test --release -p baram-can-studio scrub_speed -- --ignored --nocapture`).
#[cfg(test)]
#[test]
#[ignore]
fn scrub_speed() {
    use baram_can_proto::can::{FrameFormat, IdType};
    let n = 1_000_000;
    let rows: Vec<Row> = (0..n)
        .map(|i| Row {
            t_us: i as u64 * 200,
            ch: "CAN1".into(),
            dir: Dir::Rx,
            frame: Frame::new(0x100 + (i % 40) as u32, IdType::Std, FrameFormat::Classic, &[i as u8; 8]).unwrap(),
        })
        .collect();
    let ids = HashMap::from([("CAN1".to_string(), 1u8)]);
    let sh = crate::recorder::Shared::new(1_000_000);
    let mut r = sh.lock();
    let t = Instant::now();
    let mut rp = Replay::new("x".into(), rows, &ids, &mut r);
    println!("open {n}: {:?}", t.elapsed());
    let mut worst = std::time::Duration::ZERO;
    // 끝에서 처음까지 200 걸음으로 끌었다가 다시 끝으로 (화면 한 번에 한 걸음)
    let end = rp.end_us();
    for k in (0..=200).rev().chain(0..=200) {
        let t = Instant::now();
        rp.seek(&mut r, end * k / 200);
        worst = worst.max(t.elapsed());
    }
    println!("worst seek step: {worst:?}");
}
