//! stm32g4-fdcan 보드와 PC 가 USB CDC 로 주고받는 패킷 프로토콜.
//!
//! 원본: `stm32g4-fdcan/software/fdcan-gui/lib/cmd*.py`, `lib/err_code.py`, `lib/util.py`.
//! 이 크레이트는 `no_std` 이고 힙을 쓰지 않는다. MCU 펌웨어에서도 그대로 쓸 수 있어야 한다.
//! 바이트 순서는 모두 little-endian.
#![no_std]
#![forbid(unsafe_code)]

pub mod boot;
pub mod can;
pub mod cmd;
pub mod crc;
pub mod dev;
pub mod err;
pub mod packet;
pub mod rx2;
pub mod timing;

pub use packet::{encode, encoded_len, Packet, PacketType, ParseError, Parser, HEADER_LEN};

/// payload 를 읽거나 쓸 때 길이가 모자라면 나는 오류.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecError {
    /// 입력 payload 가 기대보다 짧다.
    Short { need: usize, got: usize },
    /// 출력 버퍼가 작다.
    BufTooSmall { need: usize, got: usize },
    /// 값이 허용 범위를 벗어났다 (DLC, 길이 등).
    Range,
}

pub(crate) fn need(buf: &[u8], n: usize) -> Result<(), CodecError> {
    if buf.len() < n {
        Err(CodecError::Short { need: n, got: buf.len() })
    } else {
        Ok(())
    }
}

pub(crate) fn room(buf: &[u8], n: usize) -> Result<(), CodecError> {
    if buf.len() < n {
        Err(CodecError::BufTooSmall { need: n, got: buf.len() })
    } else {
        Ok(())
    }
}

pub(crate) fn rd_u16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

pub(crate) fn rd_u32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
