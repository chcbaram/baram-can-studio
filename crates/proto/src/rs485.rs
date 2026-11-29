//! RS485 명령 payload. 원본: `lib/cmd_rs485.py`.
//!
//! - CMD_RS485_OPEN: `I` (baud, u32 LE)
//! - CMD_RS485_CLOSE: payload 없음
//! - CMD_RS485_DATA: PacketType::Uart, payload 는 원시 바이트

use crate::{room, CodecError};

pub fn encode_open(baud: u32, out: &mut [u8]) -> Result<usize, CodecError> {
    room(out, 4)?;
    out[..4].copy_from_slice(&baud.to_le_bytes());
    Ok(4)
}
