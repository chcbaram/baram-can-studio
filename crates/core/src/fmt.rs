//! 화면 표시용 문자열.

use alloc::string::String;
use baram_can_proto::can::{Frame, FrameFormat, IdType};
use core::fmt::Write;

/// STD 는 3자리, EXT 는 8자리 16진.
pub fn id(f: &Frame) -> String {
    let mut s = String::new();
    match f.id_type {
        IdType::Std => {
            let _ = write!(s, "{:03X}", f.id);
        }
        IdType::Ext => {
            let _ = write!(s, "{:08X}", f.id);
        }
    }
    s
}

/// 원본 GUI 의 Type 열과 같은 글자: "STD", "EXT FD", "STD FD BRS".
pub fn kind(f: &Frame) -> &'static str {
    match (f.id_type, f.format) {
        (IdType::Std, FrameFormat::Classic) => "STD",
        (IdType::Std, FrameFormat::FdNoBrs) => "STD FD",
        (IdType::Std, FrameFormat::FdBrs) => "STD FD BRS",
        (IdType::Ext, FrameFormat::Classic) => "EXT",
        (IdType::Ext, FrameFormat::FdNoBrs) => "EXT FD",
        (IdType::Ext, FrameFormat::FdBrs) => "EXT FD BRS",
    }
}

/// "01 02 0A" 처럼 대문자 16진, 공백 구분.
pub fn data_hex(f: &Frame) -> String {
    hex(f.payload())
}

pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        let _ = write!(s, "{:02X}", b);
    }
    s
}

/// 밀리초를 "mm:ss.mmm" 로. 원본은 ms % 0x10000 을 숫자로 보였다.
pub fn time_ms(t_ms: u64) -> String {
    let mut s = String::new();
    let ms = t_ms % 1000;
    let sec = (t_ms / 1000) % 60;
    let min = (t_ms / 60_000) % 60;
    let _ = write!(s, "{:02}:{:02}.{:03}", min, sec, ms);
    s
}

/// 마이크로초를 "mm:ss.mmm" 로 (표의 Time 열).
pub fn time_us(t_us: u64) -> String {
    time_ms(t_us / 1000)
}

/// 간격(µs)을 밀리초로 "12.3" (Δt · Cycle 열). PC 가 받은 시각이라 USB 묶음 때문에 0.1 ms 밑은 의미가 없다.
pub fn dt_ms(us: u64) -> String {
    let mut s = String::new();
    let _ = write!(s, "{}.{}", us / 1000, (us % 1000) / 100);
    s
}

/// Find 칸의 글자가 이 프레임에 맞는지. 대소문자 · 공백은 무시한다.
/// - ID 16진(`fmt::id` 모양)에 들어 있으면 맞음. 예) "7DF", "12"
/// - 데이터 16진에 바이트 단위로 들어 있으면 맞음. 예) "02 01 0D", "0201"
///
/// `needle` 은 `find_needle` 로 미리 정리해 둔 것 (대문자 16진만).
pub fn find_match(f: &Frame, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if id(f).contains(needle) {
        return true;
    }
    if needle.len() % 2 != 0 {
        return false;
    }
    let data = hex(f.payload()).replace(' ', "");
    // 바이트 경계(짝수 위치)에서만 맞춘다: "0102" 에서 "10" 은 맞지 않게.
    data.match_indices(needle).any(|(i, _)| i % 2 == 0)
}

/// Find 칸 글자를 `find_match` 용으로: 공백을 빼고 대문자로. 16진이 아닌 글자가 있으면 None.
pub fn find_needle(s: &str) -> Option<String> {
    let n: String = s.chars().filter(|c| !c.is_whitespace()).map(|c| c.to_ascii_uppercase()).collect();
    n.chars().all(|c| c.is_ascii_hexdigit()).then_some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        let f = Frame::new(0x7FF, IdType::Std, FrameFormat::FdBrs, &[0x01, 0xAB]).unwrap();
        assert_eq!(id(&f), "7FF");
        assert_eq!(kind(&f), "STD FD BRS");
        assert_eq!(data_hex(&f), "01 AB");
        assert_eq!(time_ms(61_005), "01:01.005");
        assert_eq!(time_us(61_005_400), "01:01.005");
        assert_eq!(dt_ms(10_250), "10.2");
    }

    #[test]
    fn find() {
        let f = Frame::new(0x7DF, IdType::Std, FrameFormat::Classic, &[0x02, 0x01, 0x0D]).unwrap();
        let m = |s: &str| find_match(&f, &find_needle(s).unwrap());
        assert!(m("7df"));
        assert!(m("01 0d"));
        assert!(m("02010D"));
        assert!(!m("10")); // 바이트 경계가 아님 (02 01 → "0201" 의 가운데)
        assert!(!m("FF"));
        assert!(m(""));
        assert_eq!(find_needle("zz"), None);
    }
}
