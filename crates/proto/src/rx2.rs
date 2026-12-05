//! 정밀 수신 `RX2` (규격 `docs/15-device-protocol.md` 8.1): 받은 프레임 묶음 `CAN_RX` 와 수 `CAN_STAT`.

use crate::can::{dlc_to_len, Frame, FrameFormat, IdType};
use crate::{need, rd_u32, room, CodecError};

/// 레코드 헤더: t_us u32, id u32, flags u8, dlc u8.
pub const REC_HEADER: usize = 10;
pub const FLAG_EXT: u8 = 0x01;
pub const FLAG_FD: u8 = 0x02;
pub const FLAG_BRS: u8 = 0x04;
pub const FLAG_ESI: u8 = 0x08;

/// `CAN_RX` 레코드 하나: 보드 시각(µs, u32 · 되돌아감) 과 프레임.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rec {
    pub t_us: u32,
    pub frame: Frame,
}

/// 레코드 하나를 쓴다 (보드 흉내 · 시험용). 쓴 바이트 수.
pub fn encode_rec(t_us: u32, f: &Frame, out: &mut [u8]) -> Result<usize, CodecError> {
    let n = REC_HEADER + f.len as usize;
    room(out, n)?;
    out[0..4].copy_from_slice(&t_us.to_le_bytes());
    out[4..8].copy_from_slice(&f.id.to_le_bytes());
    let mut flags = 0;
    if f.id_type == IdType::Ext {
        flags |= FLAG_EXT;
    }
    if f.format.is_fd() {
        flags |= FLAG_FD;
    }
    if f.format == FrameFormat::FdBrs {
        flags |= FLAG_BRS;
    }
    out[8] = flags;
    out[9] = f.dlc;
    out[REC_HEADER..n].copy_from_slice(f.payload());
    Ok(n)
}

/// `CAN_RX` DATA 를 레코드로 하나씩 읽는다. 잘린 레코드에서 멈춘다 (`Err`).
pub struct Records<'a> {
    b: &'a [u8],
}

pub fn records(data: &[u8]) -> Records<'_> {
    Records { b: data }
}

impl Iterator for Records<'_> {
    type Item = Result<Rec, CodecError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.b.is_empty() {
            return None;
        }
        if let Err(e) = need(self.b, REC_HEADER) {
            self.b = &[];
            return Some(Err(e));
        }
        let (t_us, id, flags, dlc) = (rd_u32(self.b, 0), rd_u32(self.b, 4), self.b[8], self.b[9]);
        let fd = flags & FLAG_FD != 0;
        if dlc > 15 || (!fd && dlc > 8) {
            self.b = &[];
            return Some(Err(CodecError::Range));
        }
        let len = dlc_to_len(dlc) as usize;
        if let Err(e) = need(self.b, REC_HEADER + len) {
            self.b = &[];
            return Some(Err(e));
        }
        let format = match (fd, flags & FLAG_BRS != 0) {
            (false, _) => FrameFormat::Classic,
            (true, false) => FrameFormat::FdNoBrs,
            (true, true) => FrameFormat::FdBrs,
        };
        let id_type = if flags & FLAG_EXT != 0 { IdType::Ext } else { IdType::Std };
        let data = &self.b[REC_HEADER..REC_HEADER + len];
        self.b = &self.b[REC_HEADER + len..];
        Some(Frame::new(id, id_type, format, data).map(|frame| Rec { t_us, frame }))
    }
}

/// `CAN_STAT` 28 B: 버스를 연 뒤로 센 수.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stat {
    pub t_us: u32,
    pub rx: u32,
    pub tx: u32,
    pub lost_hw: u32,
    pub lost_queue: u32,
    pub lost_usb: u32,
    pub tx_drop: u32,
}

impl Stat {
    pub const LEN: usize = 28;

    pub fn decode(b: &[u8]) -> Result<Self, CodecError> {
        need(b, Self::LEN)?;
        Ok(Self {
            t_us: rd_u32(b, 0),
            rx: rd_u32(b, 4),
            tx: rd_u32(b, 8),
            lost_hw: rd_u32(b, 12),
            lost_queue: rd_u32(b, 16),
            lost_usb: rd_u32(b, 20),
            tx_drop: rd_u32(b, 24),
        })
    }

    pub fn encode(&self, out: &mut [u8]) -> Result<usize, CodecError> {
        room(out, Self::LEN)?;
        let v = [self.t_us, self.rx, self.tx, self.lost_hw, self.lost_queue, self.lost_usb, self.tx_drop];
        for (i, x) in v.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&x.to_le_bytes());
        }
        Ok(Self::LEN)
    }

    /// 받는 쪽에서 놓친 수 (보내기 버림은 뺀다).
    pub fn lost(&self) -> u32 {
        self.lost_hw.wrapping_add(self.lost_queue).wrapping_add(self.lost_usb)
    }
}

/// 보드 시각 u32 (µs, 71.6 분마다 되돌아감) 를 이어 붙여 u64 로. 순서대로 넣는다.
/// 앞 값보다 2^31 이상 작아지면 한 바퀴 돈 것으로 본다 (조금 작아진 것은 순서가 섞인 것 — 그대로 둔다).
#[derive(Debug, Clone, Copy, Default)]
pub struct Unwrap {
    hi: u64,
    last: Option<u32>,
}

impl Unwrap {
    pub fn push(&mut self, t: u32) -> u64 {
        if let Some(l) = self.last {
            if t < l && l - t > 0x8000_0000 {
                self.hi += 1 << 32;
            } else if t > l && t - l > 0x8000_0000 && self.hi >= 1 << 32 {
                // 바퀴를 막 넘긴 뒤에 앞 바퀴의 늦은 값이 왔다
                return (self.hi - (1 << 32)) | t as u64;
            }
        }
        self.last = Some(t);
        self.hi | t as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::{encode, PacketType, Parser};

    fn hex(s: &str) -> [u8; 128] {
        let mut out = [0u8; 128];
        for (i, h) in s.split_whitespace().enumerate() {
            out[i] = u8::from_str_radix(h, 16).unwrap();
        }
        out
    }

    /// 규격 9 절: 레코드 2 개 (STD 0x123 `11 22` @1000, EXT 0x18DAF110 FD+BRS 12 B @1500).
    #[test]
    fn spec_batch_bytes() {
        let f1 = Frame::new(0x123, IdType::Std, FrameFormat::Classic, &[0x11, 0x22]).unwrap();
        let d: [u8; 12] = core::array::from_fn(|i| i as u8);
        let f2 = Frame::new(0x18DA_F110, IdType::Ext, FrameFormat::FdBrs, &d).unwrap();
        let mut data = [0u8; 64];
        let mut n = encode_rec(1000, &f1, &mut data).unwrap();
        n += encode_rec(1500, &f2, &mut data[n..]).unwrap();
        let mut buf = [0u8; 128];
        let m = encode(&mut buf, PacketType::Can, crate::cmd::CAN_RX, 0, &data[..n]).unwrap();
        let want = hex("02 FD 05 21 01 00 00 22 00 E8 03 00 00 23 01 00 00 00 02 11 22 DC 05 00 00 10 F1 DA 18 07 09 \
             00 01 02 03 04 05 06 07 08 09 0A 0B 4E");
        assert_eq!(&buf[..m], &want[..m]);

        // 다시 읽기
        let mut p: Parser<256> = Parser::new();
        let mut got = [None, None];
        for &b in &buf[..m] {
            if let Some(Ok(pk)) = p.push(b) {
                for (i, r) in records(pk.data).enumerate() {
                    got[i] = Some(r.unwrap());
                }
            }
        }
        assert_eq!(got, [Some(Rec { t_us: 1000, frame: f1 }), Some(Rec { t_us: 1500, frame: f2 })]);
    }

    #[test]
    fn bad_records_stop() {
        // 잘린 레코드
        let mut it = records(&[0, 0, 0, 0, 0x23, 1, 0, 0, 0, 8, 1, 2]);
        assert!(matches!(it.next(), Some(Err(_))));
        assert!(it.next().is_none());
        // CLASSIC 인데 dlc 9
        let mut it = records(&[0, 0, 0, 0, 0x23, 1, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(it.next(), Some(Err(CodecError::Range)));
    }

    #[test]
    fn stat_round_trip() {
        let s = Stat { t_us: 7, rx: 100, tx: 3, lost_hw: 1, lost_queue: 2, lost_usb: 4, tx_drop: 9 };
        let mut b = [0u8; Stat::LEN];
        s.encode(&mut b).unwrap();
        assert_eq!(Stat::decode(&b), Ok(s));
        assert_eq!(s.lost(), 7);
    }

    #[test]
    fn unwrap_across_wrap() {
        let mut u = Unwrap::default();
        assert_eq!(u.push(0xFFFF_FF00), 0xFFFF_FF00);
        assert_eq!(u.push(0x0000_0100), 0x1_0000_0100);
        // 넘긴 뒤 앞 바퀴의 늦은 값
        assert_eq!(u.push(0xFFFF_FFF0), 0xFFFF_FFF0);
        assert_eq!(u.push(0x0000_0200), 0x1_0000_0200);
        // 조금 앞선 값은 그대로 (섞인 순서)
        assert_eq!(u.push(0x0000_01F0), 0x1_0000_01F0);
    }
}
