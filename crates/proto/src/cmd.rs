//! 명령 번호. 원본: `lib/cmd_boot.py`, `lib/cmd_can.py`, `lib/cmd_rs485.py`.
//! 이 프로젝트는 CAN 전용이라 RS485 는 번호만 남겨 둔다 (보드 프로토콜 기록용).

// 부트로더 / 장치 정보 (PacketType::Cmd)
pub const BOOT_INFO: u16 = 0x0000;
pub const BOOT_VERSION: u16 = 0x0001;
pub const BOOT_FLASH_ERASE: u16 = 0x0003;
pub const BOOT_FLASH_WRITE: u16 = 0x0004;
pub const BOOT_FLASH_READ: u16 = 0x0005;
pub const BOOT_FW_VER: u16 = 0x0006;
pub const BOOT_FW_ERASE: u16 = 0x0007;
pub const BOOT_FW_WRITE: u16 = 0x0008;
pub const BOOT_FW_READ: u16 = 0x0009;
pub const BOOT_FW_VERIFY: u16 = 0x000A;
pub const BOOT_FW_UPDATE: u16 = 0x000B;
pub const BOOT_FW_JUMP: u16 = 0x000C;
pub const BOOT_FW_BEGIN: u16 = 0x000D;
pub const BOOT_FW_END: u16 = 0x000E;
pub const BOOT_LED: u16 = 0x0010;

// RS485
pub const RS485_OPEN: u16 = 0x0100;
pub const RS485_CLOSE: u16 = 0x0101;
/// PacketType::Uart 로 오간다.
pub const RS485_DATA: u16 = 0x0102;

// CAN
pub const CAN_OPEN: u16 = 0x0110;
pub const CAN_CLOSE: u16 = 0x0111;
/// PacketType::Can 으로 오간다. 응답을 기다리지 않는다.
pub const CAN_DATA: u16 = 0x0112;
pub const CAN_ERR_INFO: u16 = 0x0113;
pub const CAN_SET_FILTER: u16 = 0x0114;
pub const CAN_GET_FILTER: u16 = 0x0115;

/// 장치 정보 (판 2). 판 1 보드는 `ERR_CMD_NO_CMD` 로 답한다.
pub const DEV_INFO: u16 = 0x0120;
/// 받은 프레임 묶음 (RX2, TYPE=CAN).
pub const CAN_RX: u16 = 0x0121;
/// 수 · 놓친 수 (RX2, TYPE=EVENT).
pub const CAN_STAT: u16 = 0x0122;
/// 보드 주기 송신 슬롯 넣기 · 바꾸기 (PERIODIC).
pub const CAN_PERIODIC_SET: u16 = 0x0123;
/// 보드 주기 송신 멈춤 (0xFF = 모두).
pub const CAN_PERIODIC_STOP: u16 = 0x0124;
/// 슬롯 보낸 수 · 멈춤 (TYPE=EVENT).
pub const CAN_PERIODIC_STAT: u16 = 0x0125;
/// 비트 타이밍 맡기기 (다음 `CAN_OPEN` 옵션 bit3 으로 쓴다, BIT_TIMING).
pub const CAN_TIMING_SET: u16 = 0x0126;
/// 지금 들어간 비트 타이밍 (열려 있을 때).
pub const CAN_TIMING_GET: u16 = 0x0127;
/// 클럭 · 비트 타이밍 범위.
pub const CAN_TIMING_CONST: u16 = 0x0128;
