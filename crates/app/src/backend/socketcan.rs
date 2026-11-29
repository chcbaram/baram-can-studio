//! SocketCAN 백엔드 — 자리만 잡아 둠. Linux 전용. 구현은 docs/30-backends.md 참고.
//!
//! 할 일 요약:
//! - `[target.'cfg(target_os = "linux")'.dependencies] socketcan = "3"` 추가
//! - 목록: `/sys/class/net/*/type` 이 280(ARPHRD_CAN)인 인터페이스 (can0, vcan0 ...)
//! - 열기: `CanFdSocket::open(name)`. 비트레이트는 `ip link` 로 미리 설정한다 (권한 필요) —
//!   앱에서 바꾸려면 netlink(`socketcan` 의 `netlink` 기능)와 CAP_NET_ADMIN 이 필요하다.
//! - 수신 스레드: 소켓을 읽어 `Emitter::rx` (읽은 묶음마다)
//! - 시험: `sudo modprobe vcan && sudo ip link add vcan0 type vcan && sudo ip link set vcan0 up`

use super::{Device, Emitter, Target};

pub fn scan() -> Vec<Target> {
    Vec::new()
}

pub fn open(_name: &str, _em: Emitter) -> Result<Box<dyn Device>, String> {
    if !cfg!(target_os = "linux") {
        return Err("SocketCAN is Linux only".into());
    }
    Err("SocketCAN backend not implemented yet".into())
}
