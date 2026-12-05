//! 버스 부하. 프레임마다 버스를 차지한 시간을 비트 단위로 계산하고, 최근 1 초 동안 합친다.
//!
//! 프레임 비트 수는 실제 비트열을 만들어서 센다 (ISO 11898-1):
//! - Classic: SOF ~ CRC 까지 동적 스터핑. CRC-15 도 계산해서 스터핑을 정확히 센다.
//! - CAN FD: SOF ~ 데이터 끝까지 동적 스터핑, 그 뒤 stuff count + CRC(17 · 21)는 고정 스터핑(개수가 정해져 있음).
//!   BRS 면 ESI ~ CRC 를 데이터 속도로, 나머지를 기본(nominal) 속도로 센다.
//! - 끝에 CRC 구분 · ACK · ACK 구분 · EOF 7 · 프레임 사이 3 비트를 더한다.
//!
//! 한계: 장치가 본 프레임만 센다 (하드웨어 필터로 거른 것, 오류 프레임, 놓친 것은 빠진다).
//! RTR(remote) 프레임은 `Frame` 에 없어서 다루지 않는다.

use baram_can_proto::can::{Frame, FrameFormat, IdType};

/// 프레임 하나의 비트 수: (기본 속도로 도는 비트, 데이터 속도로 도는 비트).
/// BRS 가 없으면 모두 기본 속도 쪽이다.
pub fn frame_bits(f: &Frame) -> (u32, u32) {
    let ext = f.id_type == IdType::Ext;
    let fd = f.format != FrameFormat::Classic;
    let brs = f.format == FrameFormat::FdBrs;
    let mut b = Bits::default();
    b.push(false, 1); // SOF
    if ext {
        b.push_val(f.id >> 18, 11);
        b.push(true, 1); // SRR
        b.push(true, 1); // IDE
        b.push_val(f.id & 0x3FFFF, 18);
        b.push(false, 1); // RTR / RRS
    } else {
        b.push_val(f.id, 11);
        b.push(false, 1); // RTR / RRS
        b.push(false, 1); // IDE
    }
    if fd {
        b.push(true, 1); // FDF
        b.push(false, 1); // res
        b.push(brs, 1); // BRS
    } else if ext {
        b.push(false, 2); // r1, r0
    } else {
        b.push(false, 1); // r0
    }
    // 여기까지가 중재 구간(BRS 면 이 뒤부터 데이터 속도)
    let arb_len = b.len;
    if fd {
        b.push(false, 1); // ESI (error active)
    }
    b.push_val(f.dlc as u32, 4);
    for &byte in f.payload() {
        b.push_val(byte as u32, 8);
    }
    let tail = 1 + 2 + 7 + 3; // CRC 구분, ACK + ACK 구분, EOF, 프레임 사이
    if !fd {
        // Classic: CRC-15 까지 동적 스터핑
        let crc = crc15(&b);
        b.push_val(crc as u32, 15);
        // Classic 은 모두 기본 속도라 구간을 나눌 필요가 없다: 두 구간의 스터핑을 다 더한다.
        let (a, d) = b.stuff_count(arb_len);
        let total = b.len + a + d + tail;
        return (total, 0);
    }
    // FD: 데이터 끝까지 동적 스터핑. 그 뒤는 고정: stuff count 4 + CRC + 고정 스터핑 비트 ceil((4 + CRC)/4)
    let (stuff_arb, stuff_data) = b.stuff_count(arb_len);
    let crc_len: u32 = if f.len > 16 { 21 } else { 17 };
    let fixed = 4 + crc_len + (4 + crc_len).div_ceil(4);
    let arb = arb_len + stuff_arb;
    let data = (b.len - arb_len) + stuff_data + fixed;
    if brs {
        (arb + tail, data)
    } else {
        (arb + data + tail, 0)
    }
}

/// 프레임 하나가 버스를 차지하는 시간 (ns).
pub fn frame_time_ns(f: &Frame, nominal_bps: u32, data_bps: u32) -> u64 {
    let (nom, data) = frame_bits(f);
    let ns = |bits: u32, bps: u32| if bps == 0 { 0 } else { bits as u64 * 1_000_000_000 / bps as u64 };
    ns(nom, nominal_bps) + ns(data, data_bps.max(nominal_bps))
}

/// 비트열 (최대 SOF + 확장 ID + 64 바이트 + CRC < 600 비트).
struct Bits {
    v: [bool; 640],
    len: u32,
}

impl Default for Bits {
    fn default() -> Self {
        Self { v: [false; 640], len: 0 }
    }
}

impl Bits {
    fn push(&mut self, bit: bool, n: u32) {
        for _ in 0..n {
            self.v[self.len as usize] = bit;
            self.len += 1;
        }
    }

    /// 위 비트부터 `n` 비트.
    fn push_val(&mut self, val: u32, n: u32) {
        for i in (0..n).rev() {
            self.push((val >> i) & 1 == 1, 1);
        }
    }

    /// 동적 스터핑 비트 수: (앞 `split` 비트 구간에서, 그 뒤에서). 같은 값 5 비트마다 반대 비트 하나.
    /// 끼운 비트도 다음 5 비트 세기에 들어간다.
    fn stuff_count(&self, split: u32) -> (u32, u32) {
        let (mut a, mut d) = (0, 0);
        let mut last = !self.v[0];
        let mut run = 0;
        for (i, &bit) in self.v[..self.len as usize].iter().enumerate() {
            if bit == last {
                run += 1;
            } else {
                last = bit;
                run = 1;
            }
            if run == 5 {
                if (i as u32) < split {
                    a += 1;
                } else {
                    d += 1;
                }
                last = !bit;
                run = 1;
            }
        }
        (a, d)
    }
}

/// Classic CAN 의 CRC-15 (다항식 0x4599). SOF 부터 데이터 끝까지 (스터핑 전 비트).
fn crc15(b: &Bits) -> u16 {
    let mut crc: u16 = 0;
    for &bit in &b.v[..b.len as usize] {
        let nxt = bit ^ ((crc >> 14) & 1 == 1);
        crc = (crc << 1) & 0x7FFF;
        if nxt {
            crc ^= 0x4599;
        }
    }
    crc
}

/// 최근 1 초 버스 부하 · 초당 프레임 수. 100 ms 칸 10 개를 돌려 쓴다.
/// 보이는 값은 다 찬 칸만으로 셈하고(채우는 중인 칸이 섞이면 그릴 때마다 흔들린다) 0.5 초마다 바꾼다 (읽을 수 있게).
#[derive(Debug, Clone, Default)]
pub struct LoadMeter {
    /// 지금 칸이 시작한 시각 (µs).
    start_us: u64,
    idx: usize,
    busy_ns: [u64; BUCKETS],
    frames: [u32; BUCKETS],
    /// 지난 1 초 부하 중 가장 높았던 값 (%), 칸이 닫힐 때마다 본다.
    peak: f32,
    started: bool,
    /// 다 찬 칸 수 (최대 BUCKETS, 처음 1 초 동안은 그보다 적다)
    closed: usize,
    /// 보이는 값 (부하 %, 초당 프레임 수) 과 그 값을 정한 뒤 닫힌 칸 수
    shown: (f32, f32),
    since_shown: usize,
}

const BUCKETS: usize = 10;
const BUCKET_US: u64 = 100_000;
/// 보이는 값을 바꾸는 간격 (칸 수, 5 = 0.5 초)
const SHOW_EVERY: usize = 5;

impl LoadMeter {
    pub fn new() -> Self {
        Self::default()
    }

    /// 프레임 하나 (`t_us` 에, 버스 점유 `ns`).
    pub fn add(&mut self, t_us: u64, ns: u64) {
        self.roll(t_us);
        self.busy_ns[self.idx] += ns;
        self.frames[self.idx] += 1;
    }

    /// (부하 %, 초당 프레임 수) — 다 찬 칸들(최근 1 초)로, 0.5 초마다 바뀐다.
    pub fn now(&mut self, now_us: u64) -> (f32, f32) {
        self.roll(now_us);
        if !self.started {
            return (0.0, 0.0);
        }
        if self.since_shown >= SHOW_EVERY || (self.closed > 0 && self.shown == (0.0, 0.0) && self.since_shown > 0) {
            self.since_shown = 0;
            if self.closed == 0 {
                self.shown = (0.0, 0.0);
                return self.shown;
            }
            // 지금 칸(idx)을 뺀 다 찬 칸들
            let (mut busy, mut n) = (0u64, 0u32);
            for k in 1..=self.closed {
                let i = (self.idx + BUCKETS - k) % BUCKETS;
                busy += self.busy_ns[i];
                n += self.frames[i];
            }
            let window_us = self.closed as f32 * BUCKET_US as f32;
            self.shown = (busy as f32 / (window_us * 1000.0) * 100.0, n as f32 * 1_000_000.0 / window_us);
        }
        self.shown
    }

    pub fn peak(&self) -> f32 {
        self.peak
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// 시각이 지금 칸보다 앞이면(늦게 도착한 것) 지금 칸에 넣는다 — 뒤로 되돌리지 않는다.
    fn roll(&mut self, t_us: u64) {
        if !self.started {
            self.started = true;
            self.start_us = t_us - t_us % BUCKET_US;
            return;
        }
        // 1 초 넘게 비었으면 한 번에 비운다
        if t_us >= self.start_us + BUCKETS as u64 * BUCKET_US {
            // 보이는 값은 다음 칸이 닫힐 때 0 으로 바뀐다
            let peak = self.peak;
            *self = Self { started: true, start_us: t_us - t_us % BUCKET_US, peak, ..Self::default() };
            self.since_shown = SHOW_EVERY;
            return;
        }
        while t_us >= self.start_us + BUCKET_US {
            let busy: u64 = self.busy_ns.iter().sum();
            self.peak = self.peak.max(busy as f32 / (BUCKETS as f32 * BUCKET_US as f32 * 1000.0) * 100.0);
            self.idx = (self.idx + 1) % BUCKETS;
            self.busy_ns[self.idx] = 0;
            self.frames[self.idx] = 0;
            self.start_us += BUCKET_US;
            // 지금 칸이 된 자리는 이제 다 찬 칸이 아니다 → 다 찬 칸은 많아야 BUCKETS - 1
            self.closed = (self.closed + 1).min(BUCKETS - 1);
            self.since_shown += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fr(id: u32, ext: bool, fmt: FrameFormat, d: &[u8]) -> Frame {
        Frame::new(id, if ext { IdType::Ext } else { IdType::Std }, fmt, d).unwrap()
    }

    #[test]
    fn crc15_check_value() {
        // CRC-15/CAN 의 표준 검증값: "123456789" → 0x059E
        let mut b = Bits::default();
        for &c in b"123456789" {
            b.push_val(c as u32, 8);
        }
        assert_eq!(crc15(&b), 0x059E);
    }

    #[test]
    fn classic_all_zero_by_hand() {
        // SOF ~ DLC 가 모두 0 (19 비트), CRC-15 도 0 → 0 이 34 개 이어짐 → 5 개마다 스터핑 1 → 6 개.
        // 47 (고정, IFS 3 포함) + 6 = 53
        let f = fr(0, false, FrameFormat::Classic, &[]);
        assert_eq!(frame_bits(&f), (53, 0));
    }

    #[test]
    fn classic_within_bounds() {
        // 스터핑 없이 47 + 8n, 최악은 스터핑 구간(34 + 8n)의 (len-1)/4 개 더
        for (id, data) in
            [(0x123u32, &[0x11u8, 0x22, 0x33, 0x44][..]), (0x7FF, &[0xFF; 8][..]), (0x555, &[0x55; 8][..])]
        {
            let n = data.len() as u32;
            let (bits, _) = frame_bits(&fr(id, false, FrameFormat::Classic, data));
            assert!(bits >= 47 + 8 * n && bits <= 47 + 8 * n + (34 + 8 * n - 1) / 4, "{id:X}: {bits}");
        }
        let (bits, _) = frame_bits(&fr(0x18DA_F110, true, FrameFormat::Classic, &[1, 2, 3]));
        assert!((67 + 24..=67 + 24 + (54 + 24 - 1) / 4).contains(&bits), "ext {bits}");
    }

    #[test]
    fn fd_brs_splits_phases() {
        let f = fr(0x2A0, false, FrameFormat::FdBrs, &[0x0D; 12]);
        let (nom, data) = frame_bits(&f);
        // 데이터 구간: ESI 1 + DLC 4 + 96 + stuff count 4 + CRC17 + 고정 스터핑 6 = 128 (+ 동적 스터핑)
        assert!((128..=128 + 30).contains(&data), "data {data}");
        // 중재 구간: SOF..BRS 17 + 끝 13 = 30 (+ 동적 스터핑)
        assert!((30..=30 + 5).contains(&nom), "nom {nom}");
        // BRS 없으면 모두 기본 속도
        let (all, zero) = frame_bits(&fr(0x2A0, false, FrameFormat::FdNoBrs, &[0x0D; 12]));
        assert_eq!(zero, 0);
        assert_eq!(all, nom + data);
        // 500k / 2M: 30 비트 × 2 µs + 128 비트 × 0.5 µs ≈ 124 µs 안팎
        let ns = frame_time_ns(&f, 500_000, 2_000_000);
        assert!((120_000..=150_000).contains(&ns), "{ns}");
    }

    #[test]
    fn meter_window() {
        let mut m = LoadMeter::new();
        // 1 ms 마다 250 µs 점유 → 25 %
        for i in 0..2000u64 {
            m.add(i * 1000, 250_000);
        }
        let (pct, fps) = m.now(2_000_000);
        assert!((24.0..26.0).contains(&pct), "{pct}");
        assert!((950.0..1050.0).contains(&fps), "{fps}");
        assert!((24.0..26.0).contains(&m.peak()));
        // 2 초 조용하면 0
        assert_eq!(m.now(4_500_000).0, 0.0);
        // 시각이 거꾸로 와도(다른 스레드가 먼저 늦은 시각을 넣음) 터지지 않는다
        m.add(5_000_000, 1000);
        let _ = m.now(4_999_000);
        m.add(4_000_000, 1000);
    }

    /// 10 ms 주기: 언제 보아도 정확히 100 fr/s, 보이는 값은 0.5 초 동안 그대로.
    #[test]
    fn meter_steady_and_held() {
        let mut m = LoadMeter::new();
        let mut seen = alloc::vec::Vec::new();
        for i in 0..300u64 {
            let t = i * 10_000 + 3_000;
            m.add(t, 100_000);
            if t > 1_100_000 {
                seen.push(m.now(t + 4_000).1);
            }
        }
        assert!(seen.iter().all(|&f| f == 100.0), "{seen:?}");
        // 들쭉날쭉한 송신이어도 보이는 값은 0.5 초에 한 번만 바뀐다 (2 초 동안 많아야 4 번)
        let mut m = LoadMeter::new();
        let (mut t, mut last, mut changes) = (0u64, (0.0, 0.0), 0);
        for i in 0..3000u64 {
            t += (i % 7 + 1) * 1000;
            m.add(t, 50_000);
            let v = m.now(t);
            if t > 1_000_000 && t <= 3_000_000 && v != last {
                changes += 1;
            }
            last = v;
        }
        assert!(changes <= 4, "{changes}");
    }
}
