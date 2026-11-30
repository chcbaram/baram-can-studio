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

/// 개수를 천 단위 쉼표로 "1,234,567" (트레이스 줄 수).
pub fn count(n: u64) -> String {
    let digits = alloc::format!("{n}");
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// 간격(µs)을 밀리초로 "12.3" (Δt · Cycle 열). PC 가 받은 시각이라 USB 묶음 때문에 0.1 ms 밑은 의미가 없다.
pub fn dt_ms(us: u64) -> String {
    let mut s = String::new();
    let _ = write!(s, "{}.{}", us / 1000, (us % 1000) / 100);
    s
}

/// Find 칸의 찾을 거리. 한 번 만들어 두고 줄마다 `matches` 를 부른다 (줄마다 문자열을 만들지 않는다).
///
/// - ID 16진(`fmt::id` 모양: STD 3 자리, EXT 8 자리)에 들어 있으면 맞음. 예) "7DF", "12"
/// - 데이터에 바이트 단위로 들어 있으면 맞음. 예) "02 01 0D", "0201" ("0102" 의 가운데 "10" 은 아님)
///
/// 대소문자 · 공백은 무시한다.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Finder {
    /// 대문자 16진 글자 (공백 없음).
    hex: alloc::vec::Vec<u8>,
    /// 짝수 길이면 바이트로 바꾼 것.
    bytes: Option<alloc::vec::Vec<u8>>,
}

impl Finder {
    /// 16진이 아닌 글자가 있으면 None.
    pub fn new(s: &str) -> Option<Self> {
        let mut hex = alloc::vec::Vec::new();
        for c in s.chars().filter(|c| !c.is_whitespace()) {
            if !c.is_ascii_hexdigit() {
                return None;
            }
            hex.push(c.to_ascii_uppercase() as u8);
        }
        let bytes = (hex.len() % 2 == 0).then(|| hex.chunks(2).map(|p| (nibble(p[0]) << 4) | nibble(p[1])).collect());
        Some(Self { hex, bytes })
    }

    pub fn is_empty(&self) -> bool {
        self.hex.is_empty()
    }

    pub fn matches(&self, f: &Frame) -> bool {
        if self.hex.is_empty() {
            return true;
        }
        // ID 를 스택 버퍼에 16진으로
        let mut buf = [0u8; 8];
        let n = if f.id_type == IdType::Ext { 8 } else { 3 };
        for (i, b) in buf[..n].iter_mut().enumerate() {
            let shift = 4 * (n - 1 - i);
            *b = b"0123456789ABCDEF"[((f.id >> shift) & 0xF) as usize];
        }
        if contains(&buf[..n], &self.hex) {
            return true;
        }
        match &self.bytes {
            Some(b) => contains(f.payload(), b),
            None => false,
        }
    }
}

fn nibble(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        _ => c - b'A' + 10,
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    needle.len() <= hay.len() && hay.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts() {
        assert_eq!(count(0), "0");
        assert_eq!(count(999), "999");
        assert_eq!(count(1000), "1,000");
        assert_eq!(count(12_345), "12,345");
        assert_eq!(count(1_000_000), "1,000,000");
    }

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
        let m = |s: &str| Finder::new(s).unwrap().matches(&f);
        assert!(m("7df"));
        assert!(m("01 0d"));
        assert!(m("02010D"));
        assert!(!m("10")); // 바이트 경계가 아님 (02 01 → "0201" 의 가운데)
        assert!(!m("FF"));
        assert!(m(""));
        assert_eq!(Finder::new("zz"), None);
        let e = Frame::new(0x18DA_F110, IdType::Ext, FrameFormat::Classic, &[]).unwrap();
        assert!(Finder::new("DAF1").unwrap().matches(&e));
        assert!(Finder::new("018")
            .unwrap()
            .matches(&Frame::new(0x18, IdType::Std, FrameFormat::Classic, &[]).unwrap()));
    }
}
