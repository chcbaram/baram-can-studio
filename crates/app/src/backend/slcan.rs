//! slcan (Lawicel ASCII) 백엔드 — 자리만 잡아 둠. 구현은 docs/30-backends.md 참고.
//!
//! 할 일 요약:
//! - 목록: USB 시리얼 중 VID/PID 로 CANable(1D50:606F 등)을 고르거나, 사용자가 포트를 직접 고른다.
//! - 열기: `C\r`(닫기) → `S0`~`S8\r`(비트레이트) → FD 펌웨어면 `Y`(데이터 비트레이트) → `O\r`(열기)
//! - 송신: `tIIILDD..\r`(STD) / `TIIIIIIIILDD..\r`(EXT), FD 는 `d`/`D`(BRS 는 `b`/`B`) — 펌웨어마다 다름
//! - 수신: 같은 형식을 줄 단위로 파싱해 `Emitter::rx` (읽은 묶음마다)
//! - 파서는 `no_std` 로 baram-can-core 에 두면 MCU 에서도 쓸 수 있다.

use super::{Device, Emitter, Target};

pub fn scan() -> Vec<Target> {
    Vec::new()
}

pub fn open(_name: &str, _em: Emitter) -> Result<Box<dyn Device>, String> {
    Err("slcan backend not implemented yet".into())
}
