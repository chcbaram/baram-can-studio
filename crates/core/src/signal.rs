//! 신호 해석: 프레임 데이터의 비트 묶음을 물리값(모터 속도 · 위치 등)으로.
//!
//! 정의는 DBC 와 같은 모양이다 (`dbc` 모듈이 읽고 쓴다):
//! - `start` · `len`: 비트 위치와 길이. 비트 번호는 바이트 `b` 의 비트 `k`(LSB 0) = `b * 8 + k`.
//!   - Intel(@1, 리틀 엔디언): `start` 는 가장 낮은 비트.
//!   - Motorola(@0, 빅 엔디언): `start` 는 가장 높은 비트 (DBC 규칙). 거기서 아래로 내려가다
//!     바이트의 비트 0 다음은 다음 바이트의 비트 7 로 넘어간다.
//! - 물리값 = raw × `factor` + `offset` (`signed` 면 raw 를 부호 있는 수로).
//! - 멀티플렉스: `mux` 가 `Some(n)` 인 신호는 같은 메시지의 멀티플렉서 신호 값이 `n` 일 때만 있다.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use baram_can_proto::can::{Frame, IdType};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ByteOrder {
    /// 리틀 엔디언 (DBC `@1`)
    #[default]
    Intel,
    /// 빅 엔디언 (DBC `@0`)
    Motorola,
}

#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct Signal {
    pub name: String,
    pub start: u16,
    pub len: u8,
    pub order: ByteOrder,
    pub signed: bool,
    pub factor: f64,
    pub offset: f64,
    pub unit: String,
    /// 이 신호가 멀티플렉서(`M`)인가.
    pub is_mux: bool,
    /// 멀티플렉서 값이 이것일 때만 있는 신호 (`m3` → 3).
    pub mux: Option<u64>,
    /// 값 이름표 (DBC `VAL_`): raw → 이름. 예) 0 "STOP", 1 "RUN"
    pub values: Vec<(i64, String)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct Message {
    pub id: u32,
    pub ext: bool,
    pub name: String,
    /// 데이터 길이 (바이트).
    pub len: u8,
    pub signals: Vec<Signal>,
}

/// 신호 정의 모음 (DBC 하나 + 손으로 더한 것).
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct Db {
    pub messages: Vec<Message>,
}

/// 해석한 값 하나.
#[derive(Debug, Clone, PartialEq)]
pub struct Value<'a> {
    pub signal: &'a Signal,
    pub raw: i64,
    pub phys: f64,
}

impl Value<'_> {
    /// 값 이름표가 있으면 그 이름.
    pub fn label(&self) -> Option<&str> {
        self.signal.values.iter().find(|(v, _)| *v == self.raw).map(|(_, n)| n.as_str())
    }
}

impl Signal {
    /// 데이터에서 raw 값 (부호 처리까지). 데이터가 짧으면 None.
    pub fn raw(&self, data: &[u8]) -> Option<i64> {
        let len = self.len as u32;
        if len == 0 || len > 64 {
            return None;
        }
        let bit = |p: u32| -> Option<u64> {
            let byte = *data.get((p / 8) as usize)?;
            Some(((byte >> (p % 8)) & 1) as u64)
        };
        let mut v: u64 = 0;
        match self.order {
            ByteOrder::Intel => {
                for i in 0..len {
                    v |= bit(self.start as u32 + i)? << i;
                }
            }
            ByteOrder::Motorola => {
                let mut p = self.start as u32;
                for i in 0..len {
                    v = (v << 1) | bit(p)?;
                    if i + 1 < len {
                        // 바이트의 비트 0 다음은 다음 바이트의 비트 7
                        p = if p % 8 == 0 { p + 15 } else { p - 1 };
                    }
                }
            }
        }
        if self.signed && len < 64 && (v >> (len - 1)) & 1 == 1 {
            v |= !0u64 << len; // 부호 확장
        }
        Some(v as i64)
    }

    /// 이 신호가 쓰는 비트 번호들 (높은 자리부터). 편집기의 비트 배치도에 쓴다.
    pub fn bits(&self) -> Vec<u16> {
        let len = self.len.min(64) as u32;
        let mut out = Vec::with_capacity(len as usize);
        match self.order {
            ByteOrder::Intel => {
                for i in (0..len).rev() {
                    out.push(self.start + i as u16);
                }
            }
            ByteOrder::Motorola => {
                let mut p = self.start as u32;
                for i in 0..len {
                    out.push(p as u16);
                    if i + 1 < len {
                        p = if p % 8 == 0 { p + 15 } else { p - 1 };
                    }
                }
            }
        }
        out
    }

    pub fn phys(&self, raw: i64) -> f64 {
        let r = if self.signed { raw as f64 } else { raw as u64 as f64 };
        r * self.factor + self.offset
    }

    /// raw 가 가질 수 있는 범위 (부호 · 비트 수로).
    pub fn raw_range(&self) -> (i64, i64) {
        let len = self.len.clamp(1, 63) as u32;
        if self.signed {
            (-(1i64 << (len - 1)), (1i64 << (len - 1)) - 1)
        } else {
            (0, (1i64 << len) - 1)
        }
    }

    /// 물리값 → raw (반올림). 송신 줄을 신호 값으로 만들 때 쓴다.
    pub fn to_raw(&self, phys: f64) -> i64 {
        let f = if self.factor == 0.0 { 1.0 } else { self.factor };
        let x = (phys - self.offset) / f;
        (if x >= 0.0 { x + 0.5 } else { x - 0.5 }) as i64
    }

    /// raw 값을 데이터에 써 넣는다 (다른 비트는 그대로).
    pub fn write(&self, data: &mut [u8], raw: i64) {
        let len = self.len as u32;
        let v = raw as u64;
        let mut set = |p: u32, b: u64| {
            if let Some(byte) = data.get_mut((p / 8) as usize) {
                let m = 1u8 << (p % 8);
                if b & 1 == 1 {
                    *byte |= m;
                } else {
                    *byte &= !m;
                }
            }
        };
        match self.order {
            ByteOrder::Intel => {
                for i in 0..len {
                    set(self.start as u32 + i, v >> i);
                }
            }
            ByteOrder::Motorola => {
                let mut p = self.start as u32;
                for i in 0..len {
                    set(p, v >> (len - 1 - i));
                    if i + 1 < len {
                        p = if p % 8 == 0 { p + 15 } else { p - 1 };
                    }
                }
            }
        }
    }
}

impl Message {
    /// 프레임의 모든 신호 값 (멀티플렉스면 지금 값에 맞는 것만).
    pub fn decode(&self, data: &[u8]) -> Vec<Value<'_>> {
        let mux_val = self.signals.iter().find(|s| s.is_mux).and_then(|s| s.raw(data));
        self.signals
            .iter()
            .filter(|s| match s.mux {
                Some(m) => mux_val == Some(m as i64),
                None => true,
            })
            .filter_map(|s| s.raw(data).map(|raw| Value { signal: s, raw, phys: s.phys(raw) }))
            .collect()
    }
}

impl Db {
    pub fn find(&self, ext: bool, id: u32) -> Option<&Message> {
        self.messages.iter().find(|m| m.ext == ext && m.id == id)
    }

    pub fn find_mut(&mut self, ext: bool, id: u32) -> Option<&mut Message> {
        self.messages.iter_mut().find(|m| m.ext == ext && m.id == id)
    }

    pub fn for_frame(&self, f: &Frame) -> Option<&Message> {
        self.find(f.id_type == IdType::Ext, f.id)
    }

    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// 다른 정의를 합친다. 같은 ID 메시지는 `other` 것으로 바꾼다.
    pub fn merge(&mut self, other: Db) {
        let mut by_key: BTreeMap<(bool, u32), Message> =
            core::mem::take(&mut self.messages).into_iter().map(|m| ((m.ext, m.id), m)).collect();
        for m in other.messages {
            by_key.insert((m.ext, m.id), m);
        }
        self.messages = by_key.into_values().collect();
    }

    pub fn signal_count(&self) -> usize {
        self.messages.iter().map(|m| m.signals.len()).sum()
    }
}

/// 물리값을 화면에 보일 글자로: 배율이 정수면 정수로, 아니면 배율 자릿수만큼.
pub fn fmt_phys(s: &Signal, v: f64) -> String {
    let decimals = {
        let mut f = s.factor.abs();
        let mut d = 0;
        while d < 6 && f > 0.0 && (f - (f as i64) as f64).abs() > 1e-9 {
            f *= 10.0;
            d += 1;
        }
        d
    };
    alloc::format!("{v:.decimals$}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn sig(start: u16, len: u8, order: ByteOrder, signed: bool) -> Signal {
        Signal { name: "s".into(), start, len, order, signed, factor: 1.0, ..Default::default() }
    }

    #[test]
    fn intel() {
        let d = [0x34, 0x12, 0xFF, 0x80];
        assert_eq!(sig(0, 16, ByteOrder::Intel, false).raw(&d), Some(0x1234));
        assert_eq!(sig(4, 8, ByteOrder::Intel, false).raw(&d), Some(0x23));
        assert_eq!(sig(16, 16, ByteOrder::Intel, true).raw(&d), Some(0x80FFu16 as i16 as i64));
        assert_eq!(sig(24, 16, ByteOrder::Intel, false).raw(&d), None); // 데이터가 짧다
    }

    #[test]
    fn motorola() {
        // DBC 규칙: 바이트 2 · 3 의 빅 엔디언 16 비트는 start 23 (바이트 2 의 비트 7)
        let d = [0, 0, 0x1A, 0xF8];
        assert_eq!(sig(23, 16, ByteOrder::Motorola, false).raw(&d), Some(0x1AF8));
        // 바이트 0 전체: start 7, len 8
        assert_eq!(sig(7, 8, ByteOrder::Motorola, false).raw(&[0xA5]), Some(0xA5));
        // 바이트 경계를 걸치는 12 비트: start 3 → 바이트 0 의 비트 3..0, 바이트 1 의 비트 7..0
        assert_eq!(sig(3, 12, ByteOrder::Motorola, false).raw(&[0x0B, 0xCD]), Some(0xBCD));
    }

    /// 같은 DBC 정의와 데이터를 python cantools 로 해석한 값과 같아야 한다 (2026-11-29 cantools 로 뽑음).
    #[test]
    fn matches_cantools() {
        use ByteOrder::{Intel as I, Motorola as M};
        let sigs = [
            (23, 16, M, false),
            (3, 12, M, false),
            (12, 7, M, true),
            (12, 7, I, true),
            (4, 8, I, false),
            (7, 16, M, true),
        ];
        let cases: [([u8; 8], [i64; 6]); 3] = [
            ([0x0B, 0xCD, 0x1A, 0xF8, 0, 0, 0, 0], [6904, 3021, 52, 44, 208, 3021]),
            ([0x34, 0x12, 0xFF, 0x80, 1, 2, 3, 4], [65408, 1042, -53, -15, 35, 13330]),
            ([0xAA, 0x55, 0x81, 0x7E, 0xC3, 0x3C, 0xF0, 0x0F], [33150, 2645, -42, 21, 90, -21931]),
        ];
        for (data, want) in cases {
            for ((start, len, order, signed), w) in sigs.iter().zip(want) {
                assert_eq!(
                    sig(*start, *len, *order, *signed).raw(&data),
                    Some(w),
                    "{start}|{len} {order:?} {data:02X?}"
                );
            }
        }
    }

    #[test]
    fn write_reads_back() {
        for order in [ByteOrder::Intel, ByteOrder::Motorola] {
            for (start, len) in [(23u16, 16u8), (3, 12), (12, 7)] {
                let s = Signal { factor: 0.1, offset: -40.0, signed: true, ..sig(start, len, order, true) };
                let mut d = [0xAAu8; 8];
                // raw -5 → -40.5 (7 비트 부호 범위 -64..63 안)
                let raw = s.to_raw(-40.5);
                assert_eq!(raw, -5);
                s.write(&mut d, raw);
                assert_eq!(s.raw(&d), Some(raw), "{order:?} {start} {len}");
                // 다른 비트는 그대로 (0xAA)
                let mut z = [0xAAu8; 8];
                s.write(&mut z, 0);
                s.write(&mut z, raw);
                assert_eq!(z, d);
            }
        }
    }

    #[test]
    fn mux_and_labels() {
        let m = Message {
            id: 0x200,
            name: "M".into(),
            len: 2,
            signals: vec![
                Signal { name: "sel".into(), len: 8, factor: 1.0, is_mux: true, ..Default::default() },
                Signal { name: "a".into(), start: 8, len: 8, factor: 1.0, mux: Some(1), ..Default::default() },
                Signal {
                    name: "b".into(),
                    start: 8,
                    len: 8,
                    factor: 1.0,
                    mux: Some(2),
                    values: vec![(0, "STOP".into()), (1, "RUN".into())],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let names = |d: &[u8]| m.decode(d).iter().map(|v| v.signal.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&[1, 5]), ["sel", "a"]);
        assert_eq!(names(&[2, 1]), ["sel", "b"]);
        assert_eq!(m.decode(&[2, 1])[1].label(), Some("RUN"));
    }

    #[test]
    fn bit_positions() {
        // Motorola 3|12: 바이트 0 의 비트 3..0, 바이트 1 의 비트 7..0
        assert_eq!(sig(3, 12, ByteOrder::Motorola, false).bits(), [3, 2, 1, 0, 15, 14, 13, 12, 11, 10, 9, 8]);
        assert_eq!(sig(4, 3, ByteOrder::Intel, false).bits(), [6, 5, 4]);
    }

    #[test]
    fn phys_format() {
        let s = Signal { factor: 0.01, ..Default::default() };
        assert_eq!(fmt_phys(&s, 12.3456), "12.35");
        let s = Signal { factor: 1.0, ..Default::default() };
        assert_eq!(fmt_phys(&s, 1726.0), "1726");
    }
}
