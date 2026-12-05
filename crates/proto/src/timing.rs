//! 비트 타이밍 (규격 `docs/15-device-protocol.md` 8.5): 직접 정하기 `CAN_TIMING_SET`, 되읽기 `CAN_TIMING_GET`,
//! 장치의 클럭 · 범위 `CAN_TIMING_CONST`. 범위는 리눅스 `can_bittiming_const` · `can_tdc_const` 와 같은 항목이라
//! 어느 CAN 컨트롤러든 같은 형식으로 알린다. 계산은 PC 가 한다 (`baram_can_core::bittiming`).

use crate::{need, rd_u16, rd_u32, room, CodecError};

/// 구간 하나의 비트 타이밍. seg1 = prop + phase1 (tq), 동기 1 tq 는 빼고.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Phase {
    pub brp: u16,
    pub seg1: u16,
    pub seg2: u16,
    pub sjw: u16,
}

impl Phase {
    /// 비트 하나의 tq 수 (동기 1 + seg1 + seg2).
    pub const fn tq(&self) -> u32 {
        1 + self.seg1 as u32 + self.seg2 as u32
    }
    /// 비트레이트 (bit/s, 반올림).
    pub fn bitrate(&self, clock: u32) -> u32 {
        let d = self.brp as u64 * self.tq() as u64;
        (clock as u64 + d / 2).checked_div(d).unwrap_or(0) as u32
    }
    /// 샘플 포인트 (‰).
    pub fn sample_point(&self) -> u16 {
        let tq = self.tq();
        (((1 + self.seg1 as u32) * 1000 + tq / 2) / tq) as u16
    }
}

/// TDC (송수신기 지연 보정): 끔 · 자동 (장치가 정함) · 직접.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tdc {
    Off,
    #[default]
    Auto,
    Manual {
        offset: u8,
        filter: u8,
    },
}

/// `CAN_TIMING_SET` · `GET` 레코드 (16 B).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Timing {
    pub nominal: Phase,
    pub data: Phase,
    pub tdc: Tdc,
}

impl Timing {
    pub const LEN: usize = 16;

    pub fn encode(&self, out: &mut [u8]) -> Result<usize, CodecError> {
        room(out, Self::LEN)?;
        let (n, d) = (&self.nominal, &self.data);
        let b = |v: u16| v.min(255) as u8;
        out[..Self::LEN].fill(0);
        out[0..2].copy_from_slice(&n.brp.to_le_bytes());
        out[2..4].copy_from_slice(&n.seg1.to_le_bytes());
        out[4] = b(n.seg2);
        out[5] = b(n.sjw);
        out[6] = b(d.brp);
        out[7] = b(d.seg1);
        out[8] = b(d.seg2);
        out[9] = b(d.sjw);
        (out[10], out[11], out[12]) = match self.tdc {
            Tdc::Off => (0, 0, 0),
            Tdc::Auto => (1, 0, 0),
            Tdc::Manual { offset, filter } => (2, offset, filter),
        };
        Ok(Self::LEN)
    }

    pub fn decode(b: &[u8]) -> Result<Self, CodecError> {
        need(b, 13)?;
        let u = |i: usize| b[i] as u16;
        Ok(Self {
            nominal: Phase { brp: rd_u16(b, 0), seg1: rd_u16(b, 2), seg2: u(4), sjw: u(5) },
            data: Phase { brp: u(6), seg1: u(7), seg2: u(8), sjw: u(9) },
            tdc: match b[10] {
                0 => Tdc::Off,
                1 => Tdc::Auto,
                _ => Tdc::Manual { offset: b[11], filter: b[12] },
            },
        })
    }
}

/// 구간 하나의 범위 (리눅스 `can_bittiming_const` 와 같은 항목).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Limits {
    pub tseg1_min: u16,
    pub tseg1_max: u16,
    pub tseg2_min: u16,
    pub tseg2_max: u16,
    pub sjw_max: u16,
    pub brp_min: u16,
    pub brp_max: u16,
    /// prescaler 증가 단위 (1 이면 아무 값, 2 면 짝수만 …).
    pub brp_inc: u16,
}

impl Limits {
    fn decode(b: &[u8]) -> Self {
        let v = |i: usize| rd_u16(b, i * 2);
        Self {
            tseg1_min: v(0),
            tseg1_max: v(1),
            tseg2_min: v(2),
            tseg2_max: v(3),
            sjw_max: v(4),
            brp_min: v(5),
            brp_max: v(6),
            brp_inc: v(7).max(1),
        }
    }
    /// 이 구간을 정할 수 있다 (FD 가 없는 장치는 data 가 모두 0).
    pub const fn usable(&self) -> bool {
        self.tseg1_max > 0 && self.tseg2_max > 0 && self.brp_max > 0
    }
    /// 값이 범위 안인가 (SJW 는 seg2 이하).
    pub fn fits(&self, p: &Phase) -> bool {
        (self.tseg1_min..=self.tseg1_max).contains(&p.seg1)
            && (self.tseg2_min..=self.tseg2_max).contains(&p.seg2)
            && (1..=self.sjw_max.min(p.seg2)).contains(&p.sjw)
            && (self.brp_min..=self.brp_max).contains(&p.brp)
            && (p.brp - self.brp_min) % self.brp_inc == 0
    }
}

/// `CAN_TIMING_CONST` 응답 (48 B): 클럭, nominal · data 범위, TDC 범위.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TimingConst {
    /// CAN 커널 클럭 (Hz).
    pub clock: u32,
    pub nominal: Limits,
    pub data: Limits,
    /// TDC offset 최소 · 최대 (최대 0 이면 TDC 없음).
    pub tdc_offset: (u16, u16),
    pub tdc_filter: (u16, u16),
}

impl TimingConst {
    pub const LEN: usize = 48;

    pub fn decode(b: &[u8]) -> Result<Self, CodecError> {
        need(b, Self::LEN)?;
        Ok(Self {
            clock: rd_u32(b, 0),
            nominal: Limits::decode(&b[4..20]),
            data: Limits::decode(&b[20..36]),
            tdc_offset: (rd_u16(b, 36), rd_u16(b, 38)),
            tdc_filter: (rd_u16(b, 40), rd_u16(b, 42)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> [u8; 64] {
        let mut out = [0u8; 64];
        for (i, h) in s.split_whitespace().enumerate() {
            out[i] = u8::from_str_radix(h, 16).unwrap();
        }
        out
    }

    /// 1M 87.5 % (÷5, 1 + 13 + 2) · data 2M 75 % (÷2, 1 + 14 + 5), TDC 자동. 펌웨어 timingPut 과 같은 바이트.
    #[test]
    fn timing_bytes() {
        let t = Timing {
            nominal: Phase { brp: 5, seg1: 13, seg2: 2, sjw: 2 },
            data: Phase { brp: 2, seg1: 14, seg2: 5, sjw: 5 },
            tdc: Tdc::Auto,
        };
        let mut b = [0u8; 16];
        assert_eq!(t.encode(&mut b), Ok(16));
        assert_eq!(&b, &hex("05 00 0D 00 02 02 02 0E 05 05 01 00 00 00 00 00")[..16]);
        assert_eq!(Timing::decode(&b), Ok(t));
        assert_eq!((t.nominal.bitrate(80_000_000), t.nominal.sample_point()), (1_000_000, 875));
        assert_eq!((t.data.bitrate(80_000_000), t.data.sample_point()), (2_000_000, 750));
        // 되읽기는 TDC 직접 (offset 28)
        let g = hex("05 00 0D 00 02 02 02 0E 05 05 02 1C 00 00 00 00");
        assert_eq!(Timing::decode(&g).unwrap().tdc, Tdc::Manual { offset: 28, filter: 0 });
    }

    /// STM32G4 FDCAN 의 범위 (펌웨어 canCmdTimingConst 와 같은 바이트).
    #[test]
    fn const_bytes() {
        let b = hex("00 B4 C4 04 \
             02 00 00 01 02 00 80 00 80 00 01 00 00 02 01 00 \
             01 00 20 00 01 00 10 00 10 00 01 00 20 00 01 00 \
             00 00 7F 00 00 00 7F 00 00 00 00 00");
        let c = TimingConst::decode(&b[..48]).unwrap();
        assert_eq!(c.clock, 80_000_000);
        assert_eq!(
            c.nominal,
            Limits {
                tseg1_min: 2,
                tseg1_max: 256,
                tseg2_min: 2,
                tseg2_max: 128,
                sjw_max: 128,
                brp_min: 1,
                brp_max: 512,
                brp_inc: 1
            }
        );
        assert_eq!((c.data.tseg1_max, c.data.tseg2_max, c.data.brp_max), (32, 16, 32));
        assert_eq!((c.tdc_offset, c.tdc_filter), ((0, 127), (0, 127)));
        assert!(c.nominal.fits(&Phase { brp: 5, seg1: 13, seg2: 2, sjw: 2 }));
        assert!(!c.nominal.fits(&Phase { brp: 5, seg1: 13, seg2: 2, sjw: 8 }), "sjw > seg2");
        assert!(!c.data.fits(&Phase { brp: 33, seg1: 14, seg2: 5, sjw: 5 }));
        assert!(TimingConst::decode(&b[..40]).is_err());
    }
}
