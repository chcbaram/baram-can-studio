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
    }
}
