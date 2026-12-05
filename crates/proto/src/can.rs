//! CAN 명령 payload. 원본: `lib/cmd_can.py`, `tab/tab_can.py`.

use crate::{need, rd_u16, rd_u32, room, CodecError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Normal = 0,
    Monitor = 1,
    Loopback = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FrameFormat {
    #[default]
    Classic = 0,
    FdNoBrs = 1,
    FdBrs = 2,
}

impl FrameFormat {
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => FrameFormat::FdNoBrs,
            2 => FrameFormat::FdBrs,
            _ => FrameFormat::Classic,
        }
    }
    pub const fn is_fd(self) -> bool {
        !matches!(self, FrameFormat::Classic)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IdType {
    #[default]
    Std = 0,
    Ext = 1,
}

impl IdType {
    pub const fn from_u8(v: u8) -> Self {
        if v == 1 {
            IdType::Ext
        } else {
            IdType::Std
        }
    }
}

/// 비트레이트 인덱스. 펌웨어에는 이 인덱스가 그대로 간다.
/// Nominal 은 `M1` 까지만 쓴다 (원본 GUI 와 같음).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Bitrate {
    K100 = 0,
    K125 = 1,
    K250 = 2,
    #[default]
    K500 = 3,
    M1 = 4,
    M2 = 5,
    M4 = 6,
    M5 = 7,
}

impl Bitrate {
    pub const ALL: [Bitrate; 8] = [
        Bitrate::K100,
        Bitrate::K125,
        Bitrate::K250,
        Bitrate::K500,
        Bitrate::M1,
        Bitrate::M2,
        Bitrate::M4,
        Bitrate::M5,
    ];
    pub const fn label(self) -> &'static str {
        match self {
            Bitrate::K100 => "100K",
            Bitrate::K125 => "125K",
            Bitrate::K250 => "250K",
            Bitrate::K500 => "500K",
            Bitrate::M1 => "1M",
            Bitrate::M2 => "2M",
            Bitrate::M4 => "4M",
            Bitrate::M5 => "5M",
        }
    }
    /// 초당 비트 수.
    pub const fn bps(self) -> u32 {
        match self {
            Bitrate::K100 => 100_000,
            Bitrate::K125 => 125_000,
            Bitrate::K250 => 250_000,
            Bitrate::K500 => 500_000,
            Bitrate::M1 => 1_000_000,
            Bitrate::M2 => 2_000_000,
            Bitrate::M4 => 4_000_000,
            Bitrate::M5 => 5_000_000,
        }
    }
    pub const fn nominal_ok(self) -> bool {
        (self as u8) <= (Bitrate::M1 as u8)
    }
}

/// DLC 코드(0~15) → 데이터 길이.
pub const DLC_TO_LEN: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64];

pub const fn dlc_to_len(dlc: u8) -> u8 {
    DLC_TO_LEN[(dlc & 0x0F) as usize]
}

/// 길이 → 그 길이를 담는 가장 작은 DLC 코드.
pub fn len_to_dlc(len: usize) -> Option<u8> {
    DLC_TO_LEN.iter().position(|&l| l as usize >= len).map(|i| i as u8)
}

/// CMD_CAN_OPEN payload: `BBBB` (mode, frame, baud, baud_data), 판 2 는 다섯째 바이트 옵션.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OpenOpt {
    pub mode: Mode,
    pub frame: FrameFormat,
    pub baud: Bitrate,
    pub baud_data: Bitrate,
    /// 자동 재전송 (ACK 를 못 받거나 중재에 지면 다시 보낸다). 판 2 `OPEN_FLAGS` 보드만.
    pub retransmit: bool,
    /// bus-off 를 자동으로 복구하지 않는다 (버스를 다시 열어야). 판 2 `OPEN_FLAGS` 보드만.
    pub manual_recovery: bool,
    /// 받은 프레임을 `CAN_RX`(µs 시각 · 묶음)로, `CAN_STAT` 도. 판 2 `RX2` 보드만.
    pub rx2: bool,
    /// 속도 바이트 대신 이 비트 타이밍으로 연다 (먼저 `CAN_TIMING_SET`, 옵션 bit3). 판 2 `BIT_TIMING` 보드만.
    pub timing: Option<crate::timing::Timing>,
}

impl OpenOpt {
    /// 판 1 (옵션 없음).
    pub const LEN: usize = 4;
    /// 판 2 (`OPEN_FLAGS`).
    pub const LEN_FLAGS: usize = 5;
    pub const FLAG_RETRANSMIT: u8 = 0x01;
    pub const FLAG_MANUAL_RECOVERY: u8 = 0x02;
    pub const FLAG_RX2: u8 = 0x04;
    pub const FLAG_CUSTOM_TIMING: u8 = 0x08;

    /// 판 1 형식 4 B. 옵션은 보드 기본값 (stm32g4-fdcan: 재전송 끔, bus-off 자동 복구).
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, CodecError> {
        room(out, Self::LEN)?;
        out[0] = self.mode as u8;
        out[1] = self.frame as u8;
        out[2] = self.baud as u8;
        out[3] = self.baud_data as u8;
        Ok(Self::LEN)
    }

    /// 판 2 형식 5 B (옵션 바이트 포함).
    pub fn encode_flags(&self, out: &mut [u8]) -> Result<usize, CodecError> {
        room(out, Self::LEN_FLAGS)?;
        self.encode(out)?;
        out[4] = (if self.retransmit { Self::FLAG_RETRANSMIT } else { 0 })
            | (if self.manual_recovery { Self::FLAG_MANUAL_RECOVERY } else { 0 })
            | (if self.rx2 { Self::FLAG_RX2 } else { 0 })
            | (if self.timing.is_some() { Self::FLAG_CUSTOM_TIMING } else { 0 });
        Ok(Self::LEN_FLAGS)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilterType {
    #[default]
    Mask = 0,
    Range = 1,
}

/// CMD_CAN_SET_FILTER / GET_FILTER payload: `<BBII`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Filter {
    pub ftype: FilterType,
    pub id_type: IdType,
    pub id1: u32,
    pub id2: u32,
}

impl Filter {
    pub const LEN: usize = 10;
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, CodecError> {
        room(out, Self::LEN)?;
        out[0] = self.ftype as u8;
        out[1] = self.id_type as u8;
        out[2..6].copy_from_slice(&self.id1.to_le_bytes());
        out[6..10].copy_from_slice(&self.id2.to_le_bytes());
        Ok(Self::LEN)
    }
    pub fn decode(b: &[u8]) -> Result<Self, CodecError> {
        need(b, Self::LEN)?;
        Ok(Self {
            ftype: if b[0] == 1 { FilterType::Range } else { FilterType::Mask },
            id_type: IdType::from_u8(b[1]),
            id1: rd_u32(b, 2),
            id2: rd_u32(b, 6),
        })
    }
}

/// CMD_CAN_DATA payload: 헤더 `<HBBBIB` (10바이트) + 데이터 `length` 바이트.
///
/// `timestamp` 는 보드가 넣는 값이다. 원본 GUI 는 이 값을 쓰지 않고 PC 시각을 찍었다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    pub timestamp: u16,
    pub format: FrameFormat,
    pub id_type: IdType,
    pub dlc: u8,
    pub id: u32,
    pub len: u8,
    pub data: [u8; 64],
}

impl Default for Frame {
    fn default() -> Self {
        Self { timestamp: 0, format: FrameFormat::Classic, id_type: IdType::Std, dlc: 0, id: 0, len: 0, data: [0; 64] }
    }
}

impl Frame {
    pub const HEADER_LEN: usize = 10;
    pub const MAX_LEN: usize = Self::HEADER_LEN + 64;

    pub fn payload(&self) -> &[u8] {
        &self.data[..self.len as usize]
    }

    /// 데이터와 형식으로 프레임을 만든다. DLC 는 길이에서 정하고, 남는 바이트는 0 으로 채운다.
    pub fn new(id: u32, id_type: IdType, format: FrameFormat, data: &[u8]) -> Result<Self, CodecError> {
        let max = if format.is_fd() { 64 } else { 8 };
        if data.len() > max {
            return Err(CodecError::Range);
        }
        let dlc = len_to_dlc(data.len()).ok_or(CodecError::Range)?;
        let len = dlc_to_len(dlc);
        let mut f = Frame { id, id_type, format, dlc, len, ..Default::default() };
        f.data[..data.len()].copy_from_slice(data);
        Ok(f)
    }

    pub fn encode(&self, out: &mut [u8]) -> Result<usize, CodecError> {
        if self.len > 64 {
            return Err(CodecError::Range);
        }
        let total = Self::HEADER_LEN + self.len as usize;
        room(out, total)?;
        out[0..2].copy_from_slice(&self.timestamp.to_le_bytes());
        out[2] = self.format as u8;
        out[3] = self.id_type as u8;
        out[4] = self.dlc;
        out[5..9].copy_from_slice(&self.id.to_le_bytes());
        out[9] = self.len;
        out[10..total].copy_from_slice(self.payload());
        Ok(total)
    }

    pub fn decode(b: &[u8]) -> Result<Self, CodecError> {
        need(b, Self::HEADER_LEN)?;
        let len = b[9];
        if len > 64 {
            return Err(CodecError::Range);
        }
        need(b, Self::HEADER_LEN + len as usize)?;
        let mut f = Frame {
            timestamp: rd_u16(b, 0),
            format: FrameFormat::from_u8(b[2]),
            id_type: IdType::from_u8(b[3]),
            dlc: b[4],
            id: rd_u32(b, 5),
            len,
            data: [0; 64],
        };
        f.data[..len as usize].copy_from_slice(&b[10..10 + len as usize]);
        Ok(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_roundtrip() {
        let f = Frame::new(0x1234_5678, IdType::Ext, FrameFormat::FdBrs, &[1, 2, 3, 4, 5, 6, 7, 8, 9]).unwrap();
        assert_eq!(f.dlc, 9); // 9바이트 -> 12바이트 DLC
        assert_eq!(f.len, 12);
        let mut out = [0u8; Frame::MAX_LEN];
        let n = f.encode(&mut out).unwrap();
        assert_eq!(n, 22);
        assert_eq!(Frame::decode(&out[..n]).unwrap(), f);
    }

    /// Python: pack("<HBBBIB", 0, 0, 0, 8, 0x123, 8) + data
    #[test]
    fn frame_known_bytes() {
        let f = Frame::new(0x123, IdType::Std, FrameFormat::Classic, &[0xAA; 8]).unwrap();
        let mut out = [0u8; Frame::MAX_LEN];
        let n = f.encode(&mut out).unwrap();
        assert_eq!(&out[..10], &[0, 0, 0, 0, 8, 0x23, 0x01, 0, 0, 8]);
        assert_eq!(n, 18);
    }

    #[test]
    fn classic_rejects_over_8() {
        assert!(Frame::new(1, IdType::Std, FrameFormat::Classic, &[0; 9]).is_err());
    }

    #[test]
    fn dlc_table() {
        assert_eq!(len_to_dlc(0), Some(0));
        assert_eq!(len_to_dlc(8), Some(8));
        assert_eq!(len_to_dlc(13), Some(10));
        assert_eq!(len_to_dlc(64), Some(15));
        assert_eq!(len_to_dlc(65), None);
    }

    #[test]
    fn filter_roundtrip() {
        let f = Filter { ftype: FilterType::Range, id_type: IdType::Ext, id1: 0x100, id2: 0x1FF };
        let mut out = [0u8; Filter::LEN];
        f.encode(&mut out).unwrap();
        assert_eq!(Filter::decode(&out).unwrap(), f);
    }
}
