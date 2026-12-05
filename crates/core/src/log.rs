//! 송수신 메시지 기록. 원본은 pandas DataFrame + 최대 행 수 제한이었다.

use alloc::collections::VecDeque;
use baram_can_proto::can::Frame;

/// 줄 종류: 받은 · 보낸 프레임, 또는 프레임이 아닌 표시 줄(버스 오류 · 놓친 것).
/// 표시 줄은 `frame` 칸에 내용을 담는다 (`ErrInfo::frame` · `lost_frame`, 길이 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Dir {
    Rx,
    Tx,
    /// 버스 오류 (장치가 오류마다 알려 준 것)
    Err,
    /// 장치가 놓친 프레임 (frame.id = 개수)
    Lost,
}

impl Dir {
    /// 프레임 줄인가 (받은 · 보낸 것). 아니면 표시 줄.
    pub const fn is_frame(self) -> bool {
        matches!(self, Dir::Rx | Dir::Tx)
    }
}

/// 버스 오류 줄의 내용. `Entry.frame.id` 에 담는다 (종류 · 구간 · TEC · REC 를 한 바이트씩).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ErrInfo {
    /// 1 stuff, 2 form, 3 ack, 4 bit1, 5 bit0, 6 CRC, 0 알 수 없음
    pub kind: u8,
    /// 0 nominal, 1 FD data
    pub phase: u8,
    pub tec: u8,
    pub rec: u8,
}

impl ErrInfo {
    pub const fn pack(&self) -> u32 {
        self.kind as u32 | (self.phase as u32) << 8 | (self.tec as u32) << 16 | (self.rec as u32) << 24
    }
    pub const fn unpack(v: u32) -> Self {
        Self { kind: v as u8, phase: (v >> 8) as u8, tec: (v >> 16) as u8, rec: (v >> 24) as u8 }
    }
    pub const fn kind_name(&self) -> &'static str {
        match self.kind {
            1 => "stuff",
            2 => "form",
            3 => "ack",
            4 => "bit1",
            5 => "bit0",
            6 => "crc",
            _ => "unknown",
        }
    }
    /// 오류 줄의 frame 칸.
    pub fn frame(&self) -> Frame {
        marker_frame(self.pack())
    }
}

/// 놓친 줄의 frame 칸: id = 개수.
pub fn lost_frame(n: u32) -> Frame {
    marker_frame(n)
}

/// 표시 줄의 frame 칸 (길이 0, 내용은 id 에).
pub fn marker_frame(id: u32) -> Frame {
    Frame { id, ..Frame::default() }
}

#[derive(Debug, Clone, Copy)]
pub struct Entry {
    /// 기록 순번. 지워져도 계속 올라간다 (표에서 몇 개를 놓쳤는지 알 수 있게).
    pub seq: u64,
    /// 호스트 시각(µs). 시계는 호출하는 쪽이 준다 (no_std 라서).
    pub t_us: u64,
    /// 같은 ID · 채널 · 방향의 직전 프레임과의 간격(µs). 처음이면 없다 (`stats::IdStats::update`).
    pub dt_us: Option<u64>,
    /// 채널 번호. 어느 장치에서 온(나간) 것인지. 번호와 이름의 대응은 앱이 갖는다.
    pub ch: u8,
    pub dir: Dir,
    pub frame: Frame,
}

/// 개수 제한 링 버퍼. 가득 차면 가장 오래된 것부터 버린다.
pub struct MsgLog {
    cap: usize,
    next_seq: u64,
    rx_count: u64,
    tx_count: u64,
    items: VecDeque<Entry>,
}

impl MsgLog {
    /// 순번은 1 부터 (첫 줄이 1). 그래서 거르지 않고 버려진 줄이 없으면 순번 = 트레이스 줄 번호.
    pub fn new(cap: usize) -> Self {
        Self { cap: cap.max(1), next_seq: 1, rx_count: 0, tx_count: 0, items: VecDeque::with_capacity(cap.min(4096)) }
    }

    pub fn push(&mut self, t_us: u64, ch: u8, dir: Dir, frame: Frame, dt_us: Option<u64>) {
        if self.items.len() == self.cap {
            self.items.pop_front();
        }
        match dir {
            Dir::Rx => self.rx_count += 1,
            Dir::Tx => self.tx_count += 1,
            Dir::Err | Dir::Lost => {}
        }
        self.items.push_back(Entry { seq: self.next_seq, t_us, dt_us, ch, dir, frame });
        self.next_seq += 1;
    }

    /// 표에 넣지 않고 개수만 센다 (일시정지 중).
    pub fn count_only(&mut self, dir: Dir) {
        match dir {
            Dir::Rx => self.rx_count += 1,
            Dir::Tx => self.tx_count += 1,
            Dir::Err | Dir::Lost => {}
        }
    }

    /// 최대 개수를 바꾼다. 줄이면 오래된 것부터 버린다.
    pub fn set_capacity(&mut self, cap: usize) {
        self.cap = cap.max(1);
        while self.items.len() > self.cap {
            self.items.pop_front();
        }
    }

    /// 가장 오래 남아 있는 줄의 순번. 순번은 줄마다 1 씩 늘어나므로 `seq - first_seq` 가 줄 번호다.
    pub fn first_seq(&self) -> u64 {
        self.items.front().map_or(self.next_seq, |e| e.seq)
    }

    /// 다음에 들어올 줄의 순번.
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// 순번으로 찾는다. 이미 버려졌으면 None.
    pub fn get_seq(&self, seq: u64) -> Option<&Entry> {
        let first = self.first_seq();
        if seq < first {
            return None;
        }
        self.items.get((seq - first) as usize)
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// 순번 `seq` 부터 뒤를 버리고 다음 순번을 `seq` 로 되돌린다 (리플레이에서 뒤로 갈 때).
    /// 버린 만큼 개수도 줄인다. 남은 줄이 없으면 그대로 비고 다음 순번만 `seq`.
    pub fn rewind(&mut self, seq: u64) {
        while self.items.back().is_some_and(|e| e.seq >= seq) {
            if let Some(e) = self.items.pop_back() {
                match e.dir {
                    Dir::Rx => self.rx_count = self.rx_count.saturating_sub(1),
                    Dir::Tx => self.tx_count = self.tx_count.saturating_sub(1),
                    Dir::Err | Dir::Lost => {}
                }
            }
        }
        if self.items.is_empty() || seq < self.next_seq {
            self.next_seq = seq;
        }
    }

    /// 비우고 다음 순번과 개수를 정한다 (리플레이에서 링 버퍼 앞까지 되돌아가 다시 채울 때).
    pub fn reset(&mut self, next_seq: u64, rx: u64, tx: u64) {
        self.items.clear();
        self.next_seq = next_seq;
        self.rx_count = rx;
        self.tx_count = tx;
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.cap
    }

    /// 0 이 가장 오래된 것.
    pub fn get(&self, i: usize) -> Option<&Entry> {
        self.items.get(i)
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Entry> {
        self.items.iter()
    }

    pub fn rx_count(&self) -> u64 {
        self.rx_count
    }

    pub fn tx_count(&self) -> u64 {
        self.tx_count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_oldest() {
        let mut l = MsgLog::new(3);
        for i in 0..5 {
            let f = Frame { id: i, ..Default::default() };
            l.push(i as u64, (i % 2) as u8, Dir::Rx, f, None);
        }
        l.count_only(Dir::Rx);
        assert_eq!(l.len(), 3);
        assert_eq!(l.get(0).unwrap().frame.id, 2);
        assert_eq!(l.get(0).unwrap().seq, 3); // 순번은 1 부터
        assert_eq!(l.get(0).unwrap().ch, 0);
        assert_eq!(l.get(1).unwrap().ch, 1);
        assert_eq!(l.rx_count(), 6);
        assert_eq!(l.len(), 3);
        assert_eq!(l.first_seq(), 3);
        assert_eq!(l.get_seq(5).unwrap().frame.id, 4);
        assert!(l.get_seq(2).is_none());
        l.set_capacity(2);
        assert_eq!(l.first_seq(), 4);
    }

    #[test]
    fn rewind_drops_tail() {
        let mut l = MsgLog::new(10);
        for i in 0..5 {
            let dir = if i % 2 == 0 { Dir::Rx } else { Dir::Tx };
            l.push(i, 0, dir, Frame::default(), None);
        }
        // 순번 1 … 5. 4 부터 버리면 1 · 2 · 3 이 남는다
        l.rewind(4);
        assert_eq!((l.len(), l.next_seq(), l.rx_count(), l.tx_count()), (3, 4, 2, 1));
        l.push(9, 0, Dir::Rx, Frame::default(), None);
        assert_eq!(l.get_seq(4).unwrap().t_us, 9);
        l.rewind(1);
        assert!(l.is_empty());
        assert_eq!(l.next_seq(), 1);
        l.reset(7, 4, 3);
        assert_eq!((l.first_seq(), l.rx_count(), l.tx_count()), (7, 4, 3));
    }
}
