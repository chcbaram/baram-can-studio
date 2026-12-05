//! 응답 패킷 ERR 필드 값. 원본: `lib/err_code.py`.

pub const OK: u16 = 0x0000;
pub const MEMORY: u16 = 0x0001;
pub const FULL: u16 = 0x0002;
pub const EMPTY: u16 = 0x0003;
pub const NULL: u16 = 0x0004;
pub const INVALID_INDEX: u16 = 0x0005;
pub const BOOT_WRONG_CMD: u16 = 0x000A;
pub const BOOT_LED: u16 = 0x000B;
pub const BOOT_FLASH_ERASE: u16 = 0x000C;
pub const BOOT_WRONG_RANGE: u16 = 0x000D;
pub const BOOT_FLASH_WRITE: u16 = 0x000E;
pub const BOOT_BUF_OVF: u16 = 0x000F;
pub const BOOT_INVALID_FW: u16 = 0x0010;
pub const BOOT_FW_CRC: u16 = 0x0011;
pub const BOOT_JUMP_TO_FW: u16 = 0x0012;
pub const CMD_MAX_LENGTH: u16 = 0x0020;
pub const CMD_CHECKSUM: u16 = 0x0021;
/// PC 쪽에서만 쓰는 값: 응답이 시간 안에 오지 않았다.
pub const CMD_RX_TIMEOUT: u16 = 0x0022;
pub const CMD_NO_CMD: u16 = 0x0023;
/// 버스가 닫혀 있어 할 수 없다 (판 2).
pub const CAN_NOT_OPEN: u16 = 0x0040;
/// 값이 범위 밖 (판 2).
pub const CAN_BAD_PARAM: u16 = 0x0041;

/// 로그에 찍을 이름.
pub const fn name(code: u16) -> &'static str {
    match code {
        OK => "OK",
        MEMORY => "ERR_MEMORY",
        FULL => "ERR_FULL",
        EMPTY => "ERR_EMPTY",
        NULL => "ERR_NULL",
        INVALID_INDEX => "ERR_INVALID_INDEX",
        BOOT_WRONG_CMD => "ERR_BOOT_WRONG_CMD",
        BOOT_LED => "ERR_BOOT_LED",
        BOOT_FLASH_ERASE => "ERR_BOOT_FLASH_ERASE",
        BOOT_WRONG_RANGE => "ERR_BOOT_WRONG_RANGE",
        BOOT_FLASH_WRITE => "ERR_BOOT_FLASH_WRITE",
        BOOT_BUF_OVF => "ERR_BOOT_BUF_OVF",
        BOOT_INVALID_FW => "ERR_BOOT_INVALID_FW",
        BOOT_FW_CRC => "ERR_BOOT_FW_CRC",
        BOOT_JUMP_TO_FW => "ERR_BOOT_JUMP_TO_FW",
        CMD_MAX_LENGTH => "ERR_CMD_MAX_LENGTH",
        CMD_CHECKSUM => "ERR_CMD_CHECKSUM",
        CMD_RX_TIMEOUT => "ERR_CMD_RX_TIMEOUT",
        CMD_NO_CMD => "ERR_CMD_NO_CMD",
        CAN_NOT_OPEN => "ERR_CAN_NOT_OPEN",
        CAN_BAD_PARAM => "ERR_CAN_BAD_PARAM",
        _ => "ERR_UNKNOWN",
    }
}
