//! DBC 파일 읽기 · 쓰기 (자주 쓰는 부분만).
//!
//! 읽는 것: `BO_` (메시지), ` SG_` (신호, 멀티플렉서 `M` · `m<n>`), `VAL_` (값 이름표).
//! 나머지(`BU_` · `CM_` · `BA_` · `SIG_VALTYPE_` …)는 건너뛴다. float 신호(SIG_VALTYPE_)는 정수로 읽힌다.
//! 확장 ID 는 DBC 규칙대로 ID 의 비트 31 이 켜져 있다.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::signal::{ByteOrder, Db, Message, Signal};

/// 읽은 결과와 읽지 못한 줄 번호(1 부터).
pub fn parse(text: &str) -> (Db, Vec<usize>) {
    let mut db = Db::default();
    let mut bad = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        let ok = if let Some(rest) = line.strip_prefix("BO_ ") {
            parse_bo(rest).map(|m| db.messages.push(m)).is_some()
        } else if let Some(rest) = line.strip_prefix("SG_ ") {
            match (db.messages.last_mut(), parse_sg(rest)) {
                (Some(m), Some(s)) => {
                    m.signals.push(s);
                    true
                }
                _ => false,
            }
        } else if let Some(rest) = line.strip_prefix("VAL_ ") {
            parse_val(rest, &mut db).is_some()
        } else {
            true
        };
        if !ok {
            bad.push(i + 1);
        }
    }
    (db, bad)
}

/// `BO_ 2147484160 MOTOR: 8 ECU`
fn parse_bo(rest: &str) -> Option<Message> {
    let (id_s, rest) = rest.trim().split_once(' ')?;
    let (name, rest) = rest.split_once(':')?;
    let len: u8 = rest.split_whitespace().next()?.parse().ok()?;
    let raw: u32 = id_s.parse().ok()?;
    let ext = raw & 0x8000_0000 != 0;
    Some(Message { id: raw & 0x1FFF_FFFF, ext, name: name.trim().to_string(), len, signals: Vec::new() })
}

/// `speed m1 : 7|16@0- (0.1,0) [-3276.8|3276.7] "rpm" ECU`
fn parse_sg(rest: &str) -> Option<Signal> {
    let (head, body) = rest.split_once(':')?;
    let mut h = head.split_whitespace();
    let name = h.next()?.to_string();
    let (is_mux, mux) = match h.next() {
        None => (false, None),
        Some("M") => (true, None),
        Some(m) => (false, Some(m.strip_prefix('m')?.trim_end_matches('M').parse().ok()?)),
    };
    let body = body.trim();
    // 7|16@0-
    let (pos, body) = body.split_once(' ')?;
    let (start, pos) = pos.split_once('|')?;
    let (len, pos) = pos.split_once('@')?;
    let order = match pos.get(..1)? {
        "0" => ByteOrder::Motorola,
        "1" => ByteOrder::Intel,
        _ => return None,
    };
    let signed = pos.get(1..2)? == "-";
    // (0.1,0)
    let body = body.trim_start().strip_prefix('(')?;
    let (fo, body) = body.split_once(')')?;
    let (factor, offset) = fo.split_once(',')?;
    // [min|max] "unit" receivers
    let unit = body.split('"').nth(1).unwrap_or("").to_string();
    Some(Signal {
        name,
        start: start.trim().parse().ok()?,
        len: len.trim().parse().ok()?,
        order,
        signed,
        factor: factor.trim().parse().ok()?,
        offset: offset.trim().parse().ok()?,
        unit,
        is_mux,
        mux,
        values: Vec::new(),
    })
}

/// `VAL_ 512 state 0 "STOP" 1 "RUN" ;`
fn parse_val(rest: &str, db: &mut Db) -> Option<()> {
    let rest = rest.trim().trim_end_matches(';').trim();
    let (id_s, rest) = rest.split_once(' ')?;
    let (sig_name, mut rest) = rest.trim().split_once(' ')?;
    let raw: u32 = id_s.parse().ok()?;
    let m = db.find_mut(raw & 0x8000_0000 != 0, raw & 0x1FFF_FFFF)?;
    let s = m.signals.iter_mut().find(|s| s.name == sig_name)?;
    loop {
        rest = rest.trim();
        if rest.is_empty() {
            break;
        }
        let (v, r) = rest.split_once(' ')?;
        let r = r.trim().strip_prefix('"')?;
        let (label, r) = r.split_once('"')?;
        s.values.push((v.parse().ok()?, label.to_string()));
        rest = r;
    }
    Some(())
}

/// DBC 로 쓴다 (다른 도구가 읽을 수 있게 최소한의 머리 포함).
pub fn write(db: &Db) -> String {
    let mut s = String::from("VERSION \"\"\n\nNS_ :\n\nBS_:\n\nBU_: ECU\n\n");
    for m in &db.messages {
        let raw = if m.ext { m.id | 0x8000_0000 } else { m.id };
        s.push_str(&format!("BO_ {raw} {}: {} ECU\n", m.name, m.len));
        for g in &m.signals {
            let mux = if g.is_mux {
                String::from(" M")
            } else if let Some(n) = g.mux {
                format!(" m{n}")
            } else {
                String::new()
            };
            let order = if g.order == ByteOrder::Intel { 1 } else { 0 };
            let sign = if g.signed { '-' } else { '+' };
            let (min, max) = range(g);
            s.push_str(&format!(
                " SG_ {}{mux} : {}|{}@{order}{sign} ({},{}) [{min}|{max}] \"{}\" Vector__XXX\n",
                g.name, g.start, g.len, g.factor, g.offset, g.unit
            ));
        }
        s.push('\n');
    }
    for m in &db.messages {
        let raw = if m.ext { m.id | 0x8000_0000 } else { m.id };
        for g in m.signals.iter().filter(|g| !g.values.is_empty()) {
            s.push_str(&format!("VAL_ {raw} {}", g.name));
            for (v, l) in &g.values {
                s.push_str(&format!(" {v} \"{l}\""));
            }
            s.push_str(" ;\n");
        }
    }
    s
}

/// raw 범위로 계산한 물리값 범위 (DBC 의 [min|max]).
fn range(g: &Signal) -> (f64, f64) {
    let len = g.len.clamp(1, 63) as u32;
    let (lo, hi) = if g.signed { (-(1i64 << (len - 1)), (1i64 << (len - 1)) - 1) } else { (0, (1i64 << len) - 1) };
    let (a, b) = (g.phys(lo), g.phys(hi));
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"VERSION ""
NS_ :
BS_:
BU_: ECU TESTER

BO_ 528 MOTOR: 8 ECU
 SG_ speed : 0|16@1- (0.1,0) [-3276.8|3276.7] "rpm" TESTER
 SG_ position : 16|32@1- (0.01,0) [-21474836.48|21474836.47] "deg" TESTER
 SG_ state : 48|8@1+ (1,0) [0|255] "" TESTER

BO_ 2564485392 DIAG: 8 ECU
 SG_ mode M : 7|8@0+ (1,0) [0|255] "" TESTER
 SG_ temp m1 : 15|8@0+ (1,-40) [-40|215] "degC" TESTER

CM_ SG_ 528 speed "motor speed";
VAL_ 528 state 0 "STOP" 1 "RUN" 2 "FAULT" ;
"#;

    #[test]
    fn reads_sample() {
        let (db, bad) = parse(SAMPLE);
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(db.messages.len(), 2);
        let m = db.find(false, 0x210).unwrap();
        assert_eq!(m.name, "MOTOR");
        assert_eq!(m.signals[0].factor, 0.1);
        assert!(m.signals[0].signed);
        assert_eq!(m.signals[2].values.len(), 3);
        // speed -12.3 rpm = raw -123 = 0xFF85 (LE), state 1 = RUN
        let d = [0x85, 0xFF, 0x10, 0x27, 0, 0, 1, 0];
        let v = m.decode(&d);
        assert!((v[0].phys - -12.3).abs() < 1e-9);
        assert!((v[1].phys - 100.0).abs() < 1e-9); // 10000 × 0.01
        assert_eq!(v[2].label(), Some("RUN"));
        let diag = db.find(true, 0x18DA_F110).unwrap();
        assert!(diag.signals[0].is_mux);
        assert_eq!(diag.signals[1].mux, Some(1));
        assert_eq!(diag.decode(&[1, 0x7B])[1].phys, 83.0); // 123 - 40
    }

    #[test]
    fn write_round_trip() {
        let (db, _) = parse(SAMPLE);
        let (back, bad) = parse(&write(&db));
        assert!(bad.is_empty());
        assert_eq!(back, db);
    }
}
