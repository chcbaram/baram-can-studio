//! 정밀 수신 `RX2` (규격 `docs/15-device-protocol.md` 8.1): 받은 프레임 묶음 `CAN_RX` 와 수 `CAN_STAT`.

use crate::can::{dlc_to_len, Frame, FrameFormat, IdType};
use crate::{need, rd_u32, room, CodecError};

/// 레코드 헤더: t_us u32, id u32, flags u8, dlc u8.
pub const REC_HEADER: usize = 10;
pub const FLAG_EXT: u8 = 0x01;
pub const FLAG_FD: u8 = 0x02;
pub const FLAG_BRS: u8 = 0x04;
pub const FLAG_ESI: u8 = 0x08;
/// 보드가 보낸 프레임 (8.2 주기 송신 슬롯 · 8.4 송신 확인이면 PC 가 보낸 것도). 없으면 받은 것.
pub const FLAG_TX: u8 = 0x10;
/// 오류 레코드 (8.3): id 자리에 종류 · 구간 · TEC · REC, dlc 0.
pub const FLAG_ERR: u8 = 0x20;
/// 주기 송신 슬롯이 보낸 것 (8.4): 슬롯 번호는 id 의 bit 29..31.
pub const FLAG_SLOT: u8 = 0x40;

/// `CAN_RX` 레코드 하나: 보드 시각(µs, u32 · 되돌아감) 과 프레임.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rec {
    pub t_us: u32,
    /// 오류 레코드면 빈 프레임.
    pub frame: Frame,
    /// 보드가 보낸 것 (flags bit4).
    pub tx: bool,
    /// 오류 레코드 (flags bit5): [종류, 구간, TEC, REC].
    pub err: Option<[u8; 4]>,
    /// 보낸 주기 송신 슬롯 (flags bit6).
    pub slot: Option<u8>,
}

/// 레코드 하나를 쓴다 (보드 흉내 · 시험용). 쓴 바이트 수.
pub fn encode_rec(t_us: u32, f: &Frame, out: &mut [u8]) -> Result<usize, CodecError> {
    room(out, 4)?;
    out[0..4].copy_from_slice(&t_us.to_le_bytes());
    encode_frame(f, &mut out[4..]).map(|n| n + 4)
}

/// 시각 없는 프레임 레코드 `id u32, flags u8, dlc u8, data` (`CAN_PERIODIC_SET` 에도 쓴다).
pub fn encode_frame(f: &Frame, out: &mut [u8]) -> Result<usize, CodecError> {
    let n = REC_HEADER - 4 + f.len as usize;
    room(out, n)?;
    out[0..4].copy_from_slice(&f.id.to_le_bytes());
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
    out[4] = flags;
    out[5] = f.dlc;
    out[6..n].copy_from_slice(f.payload());
    Ok(n)
}

/// `CAN_PERIODIC_SET` DATA: slot, 0, period_us, count + 프레임 레코드. 쓴 바이트 수.
pub fn encode_periodic_set(
    slot: u8,
    period_us: u32,
    count: u32,
    f: &Frame,
    out: &mut [u8],
) -> Result<usize, CodecError> {
    room(out, 10)?;
    out[0] = slot;
    out[1] = 0;
    out[2..6].copy_from_slice(&period_us.to_le_bytes());
    out[6..10].copy_from_slice(&count.to_le_bytes());
    encode_frame(f, &mut out[10..]).map(|n| n + 10)
}

/// `CAN_PERIODIC_STAT` 의 슬롯 하나: 슬롯 번호, 돌고 있나, 보낸 수.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotStat {
    pub slot: u8,
    pub active: bool,
    pub sent: u32,
}

/// `CAN_PERIODIC_STAT` DATA → 슬롯들 (6 B 씩, 남는 바이트는 버린다).
pub fn slot_stats(data: &[u8]) -> impl Iterator<Item = SlotStat> + '_ {
    data.chunks_exact(6).map(|c| SlotStat { slot: c[0], active: c[1] != 0, sent: rd_u32(c, 2) })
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
        if flags & FLAG_ERR != 0 {
            let err = Some([self.b[4], self.b[5], self.b[6], self.b[7]]);
            self.b = &self.b[REC_HEADER..];
            return Some(Ok(Rec { t_us, frame: Frame::default(), tx: false, err, slot: None }));
        }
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
        let tx = flags & FLAG_TX != 0;
        let (id, slot) = if flags & FLAG_SLOT != 0 { (id & 0x1FFF_FFFF, Some((id >> 29) as u8)) } else { (id, None) };
        Some(Frame::new(id, id_type, format, data).map(|frame| Rec { t_us, frame, tx, err: None, slot }))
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
    /// 한도를 넘어 기록하지 않은 오류 (8.3). 28 B 만 보내는 보드는 0.
    pub err_dropped: u32,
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
            err_dropped: if b.len() >= 32 { rd_u32(b, 28) } else { 0 },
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
        assert_eq!(
            got,
            [
                Some(Rec { t_us: 1000, frame: f1, tx: false, err: None, slot: None }),
                Some(Rec { t_us: 1500, frame: f2, tx: false, err: None, slot: None })
            ]
        );
    }

    /// 규격 8.2: 슬롯 2, 10 ms, 계속, STD 0x123 `11 22 33`. 보드가 보낸 레코드(TX) · 슬롯 상태.
    #[test]
    fn periodic_bytes() {
        let f = Frame::new(0x123, IdType::Std, FrameFormat::Classic, &[0x11, 0x22, 0x33]).unwrap();
        let mut d = [0u8; 32];
        let n = encode_periodic_set(2, 10_000, 0, &f, &mut d).unwrap();
        assert_eq!(&d[..n], &hex("02 00 10 27 00 00 00 00 00 00 23 01 00 00 00 03 11 22 33")[..n]);
        // TX 레코드
        let mut r = [0u8; 16];
        let m = encode_rec(77, &f, &mut r).unwrap();
        r[8] |= FLAG_TX;
        assert_eq!(records(&r[..m]).next(), Some(Ok(Rec { t_us: 77, frame: f, tx: true, err: None, slot: None })));
        // 슬롯 상태 2 개
        let st = hex("02 01 64 00 00 00 05 00 0A 00 00 00");
        let v: [SlotStat; 2] = core::array::from_fn(|i| slot_stats(&st[..12]).nth(i).unwrap());
        assert_eq!(v[0], SlotStat { slot: 2, active: true, sent: 100 });
        assert_eq!(v[1], SlotStat { slot: 5, active: false, sent: 10 });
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

    /// 규격 8.3: 오류 레코드(ack, nominal, TEC 128, REC 0) 다음에 프레임 레코드.
    /// 송신 확인 (8.4): 슬롯 5 가 보낸 확장 ID 프레임. 펌웨어 rx2Append 와 같은 바이트.
    #[test]
    fn tx_confirm_slot_record() {
        // t 1000, id 0x1ABCDEF | 5 << 29, flags EXT|TX|SLOT, dlc 2, data AA BB
        let b = hex("E8 03 00 00 EF CD AB A1 51 02 AA BB");
        let r = records(&b).next().unwrap().unwrap();
        let f = Frame::new(0x1ABCDEF, IdType::Ext, FrameFormat::Classic, &[0xAA, 0xBB]).unwrap();
        assert_eq!(r, Rec { t_us: 1000, frame: f, tx: true, err: None, slot: Some(5) });
        // PC 가 보낸 것: 슬롯 없음
        let b = hex("E8 03 00 00 23 01 00 00 10 01 7F");
        let r = records(&b).next().unwrap().unwrap();
        assert_eq!((r.tx, r.slot, r.frame.id), (true, None, 0x123));
    }

    #[test]
    fn error_record() {
        let f = Frame::new(0x123, IdType::Std, FrameFormat::Classic, &[0xAA]).unwrap();
        let mut b = [0u8; 32];
        b[0..4].copy_from_slice(&500u32.to_le_bytes());
        b[4..8].copy_from_slice(&[3, 0, 128, 0]);
        b[8] = FLAG_ERR;
        let n = 10 + encode_rec(600, &f, &mut b[10..]).unwrap();
        let mut it = records(&b[..n]);
        let e = Rec { t_us: 500, frame: Frame::default(), tx: false, err: Some([3, 0, 128, 0]), slot: None };
        assert_eq!(it.next(), Some(Ok(e)));
        assert_eq!(it.next(), Some(Ok(Rec { t_us: 600, frame: f, tx: false, err: None, slot: None })));
        assert!(it.next().is_none());
        // CAN_STAT 32 B 의 err_dropped, 28 B 면 0
        let mut s = [0u8; 32];
        s[28..32].copy_from_slice(&9u32.to_le_bytes());
        assert_eq!(Stat::decode(&s).unwrap().err_dropped, 9);
        assert_eq!(Stat::decode(&s[..28]).unwrap().err_dropped, 0);
    }

    #[test]
    fn stat_round_trip() {
        let s = Stat { t_us: 7, rx: 100, tx: 3, lost_hw: 1, lost_queue: 2, lost_usb: 4, tx_drop: 9, err_dropped: 0 };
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
