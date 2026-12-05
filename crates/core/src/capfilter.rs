//! 기록 필터 (SW capture filter): 받을 때 기록에 넣기 전에 거른다. 화면 필터(찾기 · ID 목록)와 달리 버린 것은 남지 않는다.
//!
//! 표기는 candump 를 따른다. 쉼표나 빈칸으로 여럿.
//! - `123` 그 ID 하나 · `100-1FF` 범위 · `7E0:7F0` ID:마스크 (`(id & mask) == (값 & mask)`)
//! - `~` 를 앞에 붙이면 버릴 것 (예: `~7DF`)
//! - `CAN1:` 을 앞에 붙이면 그 채널에만 (예: `CAN1:100-1FF`, `CAN2:~7DF`). 채널 이름은 16진 숫자로만 된 이름이면 안 된다
//! - ID 가 3 자리 이하면 표준(11 비트), 4 자리 이상이면 확장(29 비트) — ctl 송신 표기와 같다
//!
//! 판정: 그 채널에 받을 것 규칙이 하나라도 있으면 그중 하나에 맞아야 남고, 버릴 것 규칙에 맞으면 버린다 (버릴 것이 이긴다).
//! 오류 · 놓친 수 같은 표시 줄은 거르지 않는다 (부르는 쪽이 프레임만 넘긴다).

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use baram_can_proto::can::{Frame, IdType};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Match {
    /// `(id & mask) == value`
    Mask { value: u32, mask: u32 },
    /// lo ..= hi
    Range { lo: u32, hi: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    /// 이 채널에만 (없으면 모든 채널).
    ch: Option<String>,
    ext: bool,
    m: Match,
    /// 버릴 것.
    drop: bool,
}

impl Rule {
    fn hits(&self, ch: &str, f: &Frame) -> bool {
        if self.ch.as_deref().is_some_and(|c| !c.eq_ignore_ascii_case(ch)) {
            return false;
        }
        if (f.id_type == IdType::Ext) != self.ext {
            return false;
        }
        match self.m {
            Match::Mask { value, mask } => f.id & mask == value & mask,
            Match::Range { lo, hi } => (lo..=hi).contains(&f.id),
        }
    }
    /// 이 채널에 해당하나 (받을 것 규칙이 있는지 볼 때).
    fn for_ch(&self, ch: &str) -> bool {
        self.ch.as_deref().is_none_or(|c| c.eq_ignore_ascii_case(ch))
    }
}

/// 해석한 기록 필터. 규칙이 없으면 모두 받는다.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapFilter {
    rules: Vec<Rule>,
}

/// 해석 오류: 몇 번째 항목(0 부터)과 그 글자.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub index: usize,
    pub item: String,
}

/// 16진 ID: (값, 확장인가). 범위 밖이면 None.
fn id(s: &str) -> Option<(u32, bool)> {
    if s.is_empty() || s.len() > 8 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    let ext = s.len() > 3;
    (v <= if ext { 0x1FFF_FFFF } else { 0x7FF }).then_some((v, ext))
}

fn is_hex(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit())
}

impl CapFilter {
    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let mut rules = Vec::new();
        for (index, item) in text.split([',', ' ', '\t', '\n']).filter(|s| !s.is_empty()).enumerate() {
            let err = || ParseError { index, item: item.to_string() };
            // 채널: 첫 ':' 앞이 16진 숫자가 아니면 채널 이름
            let (ch, rest) = match item.split_once(':') {
                Some((c, r)) if !is_hex(c.trim_start_matches('~')) => (Some(c.to_string()), r),
                _ => (None, item),
            };
            let (drop, body) = match rest.strip_prefix('~') {
                Some(b) => (true, b),
                None => (false, rest),
            };
            let (ext, m) = if let Some((a, b)) = body.split_once('-') {
                let ((lo, e1), (hi, e2)) = (id(a).ok_or_else(err)?, id(b).ok_or_else(err)?);
                if e1 != e2 || lo > hi {
                    return Err(err());
                }
                (e1, Match::Range { lo, hi })
            } else if let Some((a, b)) = body.split_once(':') {
                let (value, ext) = id(a).ok_or_else(err)?;
                // 마스크는 자리 수와 상관없이 ID 의 종류를 따른다
                let mask = u32::from_str_radix(b, 16).map_err(|_| err())?;
                (ext, Match::Mask { value, mask })
            } else {
                let (value, ext) = id(body).ok_or_else(err)?;
                (ext, Match::Mask { value, mask: u32::MAX })
            };
            rules.push(Rule { ch, ext, m, drop });
        }
        Ok(Self { rules })
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// 규칙 수.
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// 채널 `ch` 의 프레임 `f` 를 기록에 남기나.
    pub fn pass(&self, ch: &str, f: &Frame) -> bool {
        let mut any_keep = false;
        let mut kept = false;
        for r in &self.rules {
            if r.drop {
                if r.hits(ch, f) {
                    return false;
                }
            } else if r.for_ch(ch) {
                any_keep = true;
                kept |= r.hits(ch, f);
            }
        }
        !any_keep || kept
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use baram_can_proto::can::FrameFormat;

    fn std(id: u32) -> Frame {
        Frame::new(id, IdType::Std, FrameFormat::Classic, &[1]).unwrap()
    }
    fn ext(id: u32) -> Frame {
        Frame::new(id, IdType::Ext, FrameFormat::Classic, &[1]).unwrap()
    }

    #[test]
    fn keep_and_drop() {
        let f = CapFilter::parse("100-1FF, 7E0:7F0 ~1F0").unwrap();
        assert_eq!(f.len(), 3);
        assert!(f.pass("CAN1", &std(0x100)));
        assert!(f.pass("CAN1", &std(0x1EF)));
        assert!(!f.pass("CAN1", &std(0x1F0)), "drop wins");
        assert!(f.pass("CAN1", &std(0x7E8)), "mask");
        assert!(!f.pass("CAN1", &std(0x200)), "not in any keep rule");
        // 확장 ID 는 표준 규칙에 맞지 않는다
        assert!(!f.pass("CAN1", &ext(0x100)));
    }

    #[test]
    fn only_drop_rules_keep_the_rest() {
        let f = CapFilter::parse("~7DF").unwrap();
        assert!(!f.pass("CAN1", &std(0x7DF)));
        assert!(f.pass("CAN1", &std(0x7E8)));
        assert!(CapFilter::parse("").unwrap().pass("CAN1", &std(1)), "empty keeps all");
    }

    #[test]
    fn per_channel() {
        // CAN1 은 100 만, CAN2 는 7DF 를 빼고 모두, CAN3 은 규칙이 없으니 모두
        let f = CapFilter::parse("CAN1:100,CAN2:~7DF").unwrap();
        assert!(f.pass("CAN1", &std(0x100)));
        assert!(!f.pass("CAN1", &std(0x101)));
        assert!(f.pass("can2", &std(0x101)), "name is case-insensitive");
        assert!(!f.pass("CAN2", &std(0x7DF)));
        assert!(f.pass("CAN3", &std(0x7DF)));
        // 채널 + 마스크
        let f = CapFilter::parse("Body:7E0:7F0").unwrap();
        assert!(f.pass("Body", &std(0x7E5)));
        assert!(!f.pass("Body", &std(0x100)));
    }

    #[test]
    fn extended_ids() {
        let f = CapFilter::parse("18DA0000-18DAFFFF").unwrap();
        assert!(f.pass("CAN1", &ext(0x18DA_F110)));
        assert!(!f.pass("CAN1", &ext(0x18DB_0000)));
        // 4 자리면 확장
        let f = CapFilter::parse("0123").unwrap();
        assert!(f.pass("CAN1", &ext(0x123)));
        assert!(!f.pass("CAN1", &std(0x123)));
    }

    #[test]
    fn errors() {
        assert_eq!(CapFilter::parse("100, xyz").unwrap_err(), ParseError { index: 1, item: "xyz".into() });
        assert!(CapFilter::parse("800").is_err(), "standard ID above 7FF");
        assert!(CapFilter::parse("200-100").is_err(), "range backwards");
        assert!(CapFilter::parse("100-18DA0000").is_err(), "mixed id types");
        assert!(CapFilter::parse("CAN1:").is_err());
    }
}
