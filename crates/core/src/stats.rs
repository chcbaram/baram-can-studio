//! ID 별 통계. 수신 표의 "By ID" 보기(ID 마다 한 줄, 마지막 값으로 덮어쓰기)와 Trace 의 Δt 에 쓴다.
//!
//! 키는 (STD/EXT, ID, 채널, 방향). 같은 ID 라도 채널 · 방향이 다르면 따로 센다.
//! 정렬은 STD 먼저, 그다음 ID 순 — 상용 도구의 ID 별 보기와 같다.

use alloc::collections::BTreeMap;
use baram_can_proto::can::{Frame, IdType};

use crate::log::Dir;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub ext: bool,
    pub id: u32,
    pub ch: u8,
    pub dir: Dir,
}

impl Key {
    pub fn of(ch: u8, dir: Dir, f: &Frame) -> Self {
        Self { ext: f.id_type == IdType::Ext, id: f.id, ch, dir }
    }
}

#[derive(Debug, Clone)]
pub struct IdStat {
    /// 마지막 프레임.
    pub frame: Frame,
    pub count: u64,
    /// 마지막으로 받은(보낸) 시각 (µs).
    pub last_us: u64,
    /// 직전 프레임과의 간격 (µs). 처음 한 번은 없다.
    pub cycle_us: Option<u64>,
    /// 바이트마다 마지막으로 값이 바뀐 시각 (µs). 0 이면 바뀐 적 없음. 화면이 "최근에 바뀐 바이트" 를 강조할 때 쓴다.
    pub changed_us: [u64; 64],
}

#[derive(Debug, Default, Clone)]
pub struct IdStats {
    map: BTreeMap<Key, IdStat>,
}

impl IdStats {
    pub fn new() -> Self {
        Self::default()
    }

    /// 프레임 하나를 센다. 같은 키의 직전 프레임과의 간격(µs)을 돌려준다 (Trace 의 Δt).
    pub fn update(&mut self, t_us: u64, ch: u8, dir: Dir, f: &Frame) -> Option<u64> {
        // 표시 줄(오류 · 놓친 것)은 ID 가 없다: ID 별 보기 · 주기에 넣지 않는다
        if !dir.is_frame() {
            return None;
        }
        let key = Key::of(ch, dir, f);
        match self.map.get_mut(&key) {
            None => {
                self.map
                    .insert(key, IdStat { frame: *f, count: 1, last_us: t_us, cycle_us: None, changed_us: [0; 64] });
                None
            }
            Some(s) => {
                let dt = t_us.saturating_sub(s.last_us);
                let old = s.frame.payload();
                for (i, b) in f.payload().iter().enumerate() {
                    if old.get(i) != Some(b) {
                        s.changed_us[i] = t_us.max(1);
                    }
                }
                s.frame = *f;
                s.count += 1;
                s.last_us = t_us;
                s.cycle_us = Some(dt);
                Some(dt)
            }
        }
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// 정렬된 순서 (STD 먼저, ID 순, 채널, 방향).
    pub fn iter(&self) -> impl Iterator<Item = (&Key, &IdStat)> {
        self.map.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use baram_can_proto::can::FrameFormat;

    fn fr(id: u32, ext: bool, d: &[u8]) -> Frame {
        let t = if ext { IdType::Ext } else { IdType::Std };
        Frame::new(id, t, FrameFormat::Classic, d).unwrap()
    }

    #[test]
    fn cycle_count_and_changed_bytes() {
        let mut s = IdStats::new();
        assert_eq!(s.update(1_000, 1, Dir::Rx, &fr(0x100, false, &[1, 2, 3])), None);
        assert_eq!(s.update(11_000, 1, Dir::Rx, &fr(0x100, false, &[1, 9, 3])), Some(10_000));
        let (_, st) = s.iter().next().unwrap();
        assert_eq!(st.count, 2);
        assert_eq!(st.cycle_us, Some(10_000));
        assert_eq!(&st.changed_us[..3], &[0, 11_000, 0]);
    }

    #[test]
    fn keys_are_separate_and_sorted() {
        let mut s = IdStats::new();
        s.update(0, 2, Dir::Rx, &fr(0x200, false, &[]));
        s.update(0, 1, Dir::Rx, &fr(0x10, true, &[]));
        s.update(0, 1, Dir::Rx, &fr(0x200, false, &[]));
        s.update(0, 1, Dir::Tx, &fr(0x200, false, &[]));
        let keys: alloc::vec::Vec<_> = s.iter().map(|(k, _)| (k.ext, k.id, k.ch, k.dir)).collect();
        assert_eq!(
            keys,
            [
                (false, 0x200, 1, Dir::Rx),
                (false, 0x200, 1, Dir::Tx),
                (false, 0x200, 2, Dir::Rx),
                (true, 0x10, 1, Dir::Rx),
            ]
        );
    }
}
