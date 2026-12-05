//! 기록 파일 형식: CSV · candump 로그 · Vector ASC. 쓰기(줄 만들기)와 읽기(줄 해석)만 한다 — 파일 입출력은 앱이.
//!
//! | 형식 | 확장자 | 시각 | 채널 | 방향 |
//! |---|---|---|---|---|
//! | CSV (이 앱) | `.csv` | 측정 시작부터 초 | 이름 그대로 | Rx · Tx |
//! | candump `-l` | `.log` | 유닉스 시각(초) | 인터페이스 이름 칸 | 없음 (읽으면 Rx) |
//! | Vector ASC | `.asc` | 측정 시작부터 초 | 번호(1 부터) | Rx · Tx |
//!
//! - candump: `(1700000000.123456) CAN1 123#11223344`, FD 는 `123##<플래그><데이터>` (플래그 1 = BRS).
//!   ID 가 8 자리면 확장 ID. 오류 프레임 · 원격 프레임은 읽을 때 건너뛴다.
//! - ASC: Classic `시각 채널 ID[x] Rx d DLC 데이터…`, FD `시각 CANFD 채널 Rx ID[x] BRS ESI DLC 길이 데이터… (이후 칸은 0)`.
//!   python-can 의 ASC 쓰기와 같은 칸 순서. 날짜는 UTC 로 쓴다.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use baram_can_proto::can::{len_to_dlc, Frame, FrameFormat, IdType};

use crate::log::Dir;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Csv,
    Candump,
    Asc,
}

impl Format {
    /// 파일 확장자로 고른다 (대소문자 무시). 모르면 None.
    pub fn from_ext(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "csv" => Some(Self::Csv),
            "log" => Some(Self::Candump),
            "asc" => Some(Self::Asc),
            _ => None,
        }
    }

    /// 내용의 첫 줄로 고른다 (확장자가 없거나 틀릴 때).
    pub fn sniff(text: &str) -> Option<Self> {
        let first = text.lines().map(str::trim).find(|l| !l.is_empty())?;
        if first.starts_with('(') {
            Some(Self::Candump)
        } else if first.starts_with("date ") || first.starts_with("base ") || first.contains("Triggerblock") {
            Some(Self::Asc)
        } else if first.starts_with("Time,") {
            Some(Self::Csv)
        } else {
            None
        }
    }
}

/// 파일 한 줄 = 프레임 하나.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// 시각 (µs). 쓸 때는 앱 기준 시각, 읽으면 파일의 첫 프레임을 0 으로.
    pub t_us: u64,
    pub ch: String,
    pub dir: Dir,
    pub frame: Frame,
}

/// 줄을 만든다. 시각은 `base_t_us` 를 측정 시작(0 초)으로, 그 순간의 유닉스 시각이 `base_unix_us`.
pub struct LogWriter {
    fmt: Format,
    base_t_us: u64,
    base_unix_us: u64,
    /// ASC 채널 번호 (이름 → 1 부터, 처음 나온 순서).
    chans: Vec<String>,
}

pub const CSV_HEADER: &str = "Time,Ch,Dir,ID,Ext,FD,BRS,DLC,Len,Data";

impl LogWriter {
    pub fn new(fmt: Format, base_t_us: u64, base_unix_us: u64) -> Self {
        Self { fmt, base_t_us, base_unix_us, chans: Vec::new() }
    }

    /// ASC 채널 번호 (이름 → 1 부터, 처음 나온 순서).
    fn asc_chan(&mut self, ch: &str) -> usize {
        match self.chans.iter().position(|c| c == ch) {
            Some(i) => i + 1,
            None => {
                self.chans.push(ch.to_string());
                self.chans.len()
            }
        }
    }

    /// 파일 머리 (줄 끝 포함). candump 는 없다.
    pub fn header(&self) -> String {
        match self.fmt {
            Format::Csv => format!("{CSV_HEADER}\n"),
            Format::Candump => String::new(),
            Format::Asc => {
                let d = asc_date(self.base_unix_us);
                format!(
                    "date {d}\nbase hex  timestamps absolute\ninternal events logged\n// version 9.0.0\nBegin Triggerblock {d}\n   0.000000 Start of measurement\n"
                )
            }
        }
    }

    /// 파일 끝 (ASC 만).
    pub fn footer(&self) -> String {
        match self.fmt {
            Format::Asc => String::from("End TriggerBlock\n"),
            _ => String::new(),
        }
    }

    /// 프레임 한 줄 (줄 끝 포함). 표시 줄(오류 · 놓친 것): CSV 는 방향 `ERR` · `LOST` (ID 칸에 내용),
    /// ASC 는 오류만 `ErrorFrame`, candump 은 쓰지 않는다 (빈 글).
    pub fn line(&mut self, t_us: u64, ch: &str, dir: Dir, f: &Frame) -> String {
        let rel = t_us.saturating_sub(self.base_t_us);
        if !dir.is_frame() {
            return match (self.fmt, dir) {
                (Format::Csv, _) => format!(
                    "{},{},{},{:X},0,0,0,0,0,\n",
                    secs(rel),
                    ch.replace(',', " "),
                    if dir == Dir::Err { "ERR" } else { "LOST" },
                    f.id
                ),
                (Format::Asc, Dir::Err) => format!("{:>11} {} ErrorFrame\n", secs(rel), self.asc_chan(ch)),
                _ => String::new(),
            };
        }
        let ext = f.id_type == IdType::Ext;
        let fd = f.format != FrameFormat::Classic;
        let brs = f.format == FrameFormat::FdBrs;
        let dir_s = if dir == Dir::Tx { "Tx" } else { "Rx" };
        match self.fmt {
            Format::Csv => format!(
                "{},{},{},{},{},{},{},{},{},{}\n",
                secs(rel),
                ch.replace(',', " "),
                dir_s,
                id_hex(f),
                ext as u8,
                fd as u8,
                brs as u8,
                f.dlc,
                f.len,
                crate::fmt::hex(f.payload())
            ),
            Format::Candump => {
                let mut data = String::new();
                for b in f.payload() {
                    data.push_str(&format!("{b:02X}"));
                }
                let sep = if fd { format!("##{}", if brs { 1 } else { 0 }) } else { String::from("#") };
                let iface: String = ch.chars().map(|c| if c.is_whitespace() { '_' } else { c }).collect();
                format!("({}) {} {}{}{}\n", secs(self.base_unix_us + rel), iface, id_hex(f), sep, data)
            }
            Format::Asc => {
                let n = self.asc_chan(ch);
                let id = format!("{:X}{}", f.id, if ext { "x" } else { "" });
                let data = crate::fmt::hex(f.payload());
                if fd {
                    let flags = 0x1000 | if brs { 0x2000 } else { 0 };
                    format!(
                        "{:>11} CANFD {n:>3} {dir_s:<4} {id:>8} {} 0 {:x} {:>2} {data} 0 0 {flags:X} 0 0 0 0 0\n",
                        secs(rel),
                        brs as u8,
                        f.dlc,
                        f.len
                    )
                } else {
                    format!("{:>11} {n}  {id:<15} {dir_s:<4} d {:x} {data}\n", secs(rel), f.dlc)
                }
            }
        }
    }
}

/// 읽은 결과: 프레임들 (첫 프레임 시각이 0) 과 건너뛴 줄 수.
pub fn parse(fmt: Format, text: &str) -> (Vec<Row>, usize) {
    let mut rows = Vec::new();
    let mut skipped = 0;
    let mut asc_dec = false;
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            continue;
        }
        let r = match fmt {
            Format::Csv => {
                if line.starts_with("Time,") {
                    continue;
                }
                parse_csv(line).or_else(|| parse_csv_marker(line))
            }
            Format::Candump => parse_candump(line),
            Format::Asc => {
                if line.starts_with("base ") {
                    asc_dec = line.split_whitespace().nth(1) == Some("dec");
                    continue;
                }
                // 머리 줄 · 끝 줄 · 측정 시작 같은 이벤트는 프레임이 아니다
                let first = line.split_whitespace().next().unwrap_or("");
                if parse_secs(first).is_none() {
                    continue;
                }
                match parse_asc(line, asc_dec) {
                    AscLine::Frame(r) => Some(r),
                    AscLine::Other => continue,
                    AscLine::Bad => None,
                }
            }
        };
        match r {
            Some(r) => rows.push(r),
            None => skipped += 1,
        }
    }
    // 첫 프레임을 0 으로 (candump 는 유닉스 시각, 나머지도 측정 시작이 0 이 아닐 수 있다)
    if let Some(t0) = rows.iter().map(|r| r.t_us).min() {
        for r in &mut rows {
            r.t_us -= t0;
        }
    }
    (rows, skipped)
}

fn parse_csv(line: &str) -> Option<Row> {
    let f: Vec<&str> = line.split(',').map(str::trim).collect();
    if f.len() < 10 {
        return None;
    }
    let bit = |s: &str| s == "1";
    let frame = make_frame(
        u32::from_str_radix(f[3], 16).ok()?,
        bit(f[4]),
        bit(f[5]),
        bit(f[6]),
        &crate::txlist::parse_hex(f[9])?,
    )?;
    Some(Row { t_us: parse_secs(f[0])?, ch: f[1].to_string(), dir: parse_dir(f[2])?, frame })
}

/// CSV 표시 줄: `시각,채널,ERR|LOST,내용(16진),…`
fn parse_csv_marker(line: &str) -> Option<Row> {
    let f: Vec<&str> = line.split(',').map(str::trim).collect();
    let dir = match *f.get(2)? {
        "ERR" => Dir::Err,
        "LOST" => Dir::Lost,
        _ => return None,
    };
    let id = u32::from_str_radix(f.get(3)?, 16).ok()?;
    Some(Row { t_us: parse_secs(f[0])?, ch: f[1].to_string(), dir, frame: crate::log::marker_frame(id) })
}

fn parse_candump(line: &str) -> Option<Row> {
    // (시각) 인터페이스 프레임 [R|T]
    let rest = line.strip_prefix('(')?;
    let (ts, rest) = rest.split_once(')')?;
    let mut it = rest.split_whitespace();
    let iface = it.next()?;
    let frame_s = it.next()?;
    let dir = match it.next() {
        Some("T") => Dir::Tx,
        _ => Dir::Rx,
    };
    let (id_s, data_s, fd) = match frame_s.split_once("##") {
        Some((id, d)) => (id, d, true),
        None => {
            let (id, d) = frame_s.split_once('#')?;
            (id, d, false)
        }
    };
    if data_s.starts_with('R') {
        return None; // 원격 프레임
    }
    let id = u32::from_str_radix(id_s, 16).ok()?;
    let ext = id_s.len() > 3;
    let (brs, data_hex) = if fd {
        let flags = u8::from_str_radix(data_s.get(..1)?, 16).ok()?;
        (flags & 1 == 1, data_s.get(1..)?)
    } else {
        (false, data_s)
    };
    let frame = make_frame(id, ext, fd, brs, &crate::txlist::parse_hex(data_hex)?)?;
    Some(Row { t_us: parse_secs(ts)?, ch: iface.to_string(), dir, frame })
}

enum AscLine {
    Frame(Row),
    /// 프레임이 아닌 이벤트 (오류 프레임, 상태 등)
    Other,
    Bad,
}

fn parse_asc(line: &str, dec: bool) -> AscLine {
    let t: Vec<&str> = line.split_whitespace().collect();
    let Some(time) = t.first().and_then(|s| parse_secs(s)) else { return AscLine::Bad };
    let id_of = |s: &str| -> Option<(u32, bool)> {
        let (s, ext) = match s.strip_suffix(['x', 'X']) {
            Some(s) => (s, true),
            None => (s, false),
        };
        let id = if dec { s.parse().ok()? } else { u32::from_str_radix(s, 16).ok()? };
        Some((id, ext || id > 0x7FF))
    };
    let row = |ch: &str, dir: &str, frame: Option<Frame>| match (frame, parse_dir(dir)) {
        (Some(frame), Some(dir)) => AscLine::Frame(Row { t_us: time, ch: format!("CAN{ch}"), dir, frame }),
        _ => AscLine::Bad,
    };
    if t.get(1) == Some(&"CANFD") {
        // 시각 CANFD 채널 방향 ID [이름] BRS ESI DLC 길이 데이터…
        if t.len() < 9 {
            return AscLine::Bad;
        }
        let Some((id, ext)) = id_of(t[4]) else { return AscLine::Bad };
        // 기호 이름 칸이 있으면 한 칸 밀린다
        let k = if matches!(t[5], "0" | "1") { 5 } else { 6 };
        let (Some(brs), Some(len)) = (t.get(k), t.get(k + 3).and_then(|s| s.parse::<usize>().ok())) else {
            return AscLine::Bad;
        };
        let bytes: Option<Vec<u8>> =
            t.get(k + 4..k + 4 + len).map(|d| d.iter().filter_map(|b| u8::from_str_radix(b, 16).ok()).collect());
        let frame = bytes.filter(|b| b.len() == len).and_then(|b| make_frame(id, ext, true, *brs == "1", &b));
        return row(t[2], t[3], frame);
    }
    // 시각 채널 ErrorFrame: 오류 줄 (종류는 담지 않는다)
    if t.get(2) == Some(&"ErrorFrame") && t[1].parse::<u8>().is_ok() {
        let frame = crate::log::ErrInfo::default().frame();
        return AscLine::Frame(Row { t_us: time, ch: format!("CAN{}", t[1]), dir: Dir::Err, frame });
    }
    // 시각 채널 ID 방향 d DLC 데이터…
    if t.len() < 6 || t[4] != "d" || t[1].parse::<u8>().is_err() {
        return AscLine::Other;
    }
    let Some((id, ext)) = id_of(t[2]) else { return AscLine::Bad };
    let Ok(dlc) = u8::from_str_radix(t[5], 16) else { return AscLine::Bad };
    let len = (dlc as usize).min(8);
    let bytes: Option<Vec<u8>> =
        t.get(6..6 + len).map(|d| d.iter().filter_map(|b| u8::from_str_radix(b, 16).ok()).collect());
    let frame = bytes.filter(|b| b.len() == len).and_then(|b| make_frame(id, ext, false, false, &b));
    row(t[1], t[3], frame)
}

fn make_frame(id: u32, ext: bool, fd: bool, brs: bool, data: &[u8]) -> Option<Frame> {
    let id_type = if ext { IdType::Ext } else { IdType::Std };
    if id > if ext { 0x1FFF_FFFF } else { 0x7FF } {
        return None; // candump 의 오류 프레임(0x2000_0000 깃발) 등
    }
    let format = match (fd, brs) {
        (false, _) => FrameFormat::Classic,
        (true, false) => FrameFormat::FdNoBrs,
        (true, true) => FrameFormat::FdBrs,
    };
    // FD 길이는 DLC 칸에 맞게 0 으로 채운다 (예: 10 바이트 → 12)
    let dlc = len_to_dlc(data.len())?;
    let mut buf = Vec::from(data);
    buf.resize(baram_can_proto::can::dlc_to_len(dlc) as usize, 0);
    let mut f = Frame::new(id, id_type, format, &buf).ok()?;
    f.dlc = dlc;
    Some(f)
}

fn parse_dir(s: &str) -> Option<Dir> {
    match s {
        "Rx" | "rx" | "RX" => Some(Dir::Rx),
        "Tx" | "tx" | "TX" => Some(Dir::Tx),
        _ => None,
    }
}

fn id_hex(f: &Frame) -> String {
    if f.id_type == IdType::Ext {
        format!("{:08X}", f.id)
    } else {
        format!("{:03X}", f.id)
    }
}

/// µs → "초.마이크로초" (예: 12.000345)
fn secs(us: u64) -> String {
    format!("{}.{:06}", us / 1_000_000, us % 1_000_000)
}

/// "12.000345" → µs. 소수 자리가 6 보다 짧거나 길어도 받는다.
fn parse_secs(s: &str) -> Option<u64> {
    let (i, f) = s.split_once('.').unwrap_or((s, ""));
    if i.is_empty() || !i.bytes().all(|b| b.is_ascii_digit()) || !f.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut frac: u64 = 0;
    for (k, b) in f.bytes().take(6).enumerate() {
        frac += (b - b'0') as u64 * 10u64.pow(5 - k as u32);
    }
    Some(i.parse::<u64>().ok()? * 1_000_000 + frac)
}

/// ASC 머리의 날짜 "Sun Nov 29 13:14:02.000 2026" (UTC).
fn asc_date(unix_us: u64) -> String {
    const WD: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MON: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let secs = unix_us / 1_000_000;
    let ms = (unix_us / 1000) % 1000;
    let days = secs / 86_400;
    let rem = secs % 86_400;
    // 날짜 ← 1970-01-01 부터 일 수 (Howard Hinnant 의 civil_from_days)
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!(
        "{} {} {:02} {:02}:{:02}:{:02}.{:03} {}",
        WD[(days % 7) as usize],
        MON[(m - 1) as usize],
        d,
        rem / 3600,
        (rem / 60) % 60,
        rem % 60,
        ms,
        y
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn frames() -> Vec<(u64, &'static str, Dir, Frame)> {
        let std = |id, d: &[u8]| Frame::new(id, IdType::Std, FrameFormat::Classic, d).unwrap();
        vec![
            (1_000_000, "CAN1", Dir::Rx, std(0x123, &[0x11, 0x22, 0x33, 0x44])),
            (
                1_010_500,
                "CAN2",
                Dir::Tx,
                Frame::new(0x18DA_F110, IdType::Ext, FrameFormat::Classic, &[2, 0x10, 3]).unwrap(),
            ),
            (1_020_000, "CAN1", Dir::Rx, Frame::new(0x2A0, IdType::Std, FrameFormat::FdBrs, &[0x0D; 12]).unwrap()),
            (1_030_000, "CAN2", Dir::Rx, Frame::new(0x1, IdType::Std, FrameFormat::FdNoBrs, &[1; 64]).unwrap()),
            (1_040_000, "CAN1", Dir::Rx, std(0x7FF, &[])),
        ]
    }

    fn write(fmt: Format) -> String {
        let mut w = LogWriter::new(fmt, 1_000_000, 1_764_421_442_000_000);
        let mut s = w.header();
        for (t, ch, d, f) in frames() {
            s.push_str(&w.line(t, ch, d, &f));
        }
        s.push_str(&w.footer());
        s
    }

    #[test]
    fn round_trip_csv_and_asc() {
        for fmt in [Format::Csv, Format::Asc] {
            let text = write(fmt);
            assert_eq!(Format::sniff(&text), Some(fmt));
            let (rows, skipped) = parse(fmt, &text);
            assert_eq!(skipped, 0, "{fmt:?}\n{text}");
            let want = frames();
            assert_eq!(rows.len(), want.len());
            for (r, (t, ch, d, f)) in rows.iter().zip(want) {
                assert_eq!(r.t_us, t - 1_000_000, "{fmt:?}");
                assert_eq!(r.frame, f, "{fmt:?}");
                assert_eq!(r.dir, d, "{fmt:?}");
                assert_eq!(r.ch, ch, "{fmt:?}"); // ASC 는 번호 → CANn, 처음 나온 순서가 CAN1 · CAN2 라 같다
            }
        }
    }

    #[test]
    fn round_trip_candump() {
        let text = write(Format::Candump);
        assert!(text.starts_with("(1764421442.000000) CAN1 123#11223344\n"), "{text}");
        assert!(text.contains(" CAN1 2A0##10D0D0D0D0D0D0D0D0D0D0D0D\n"));
        let (rows, skipped) = parse(Format::Candump, &text);
        assert_eq!(skipped, 0);
        for (r, (t, _, _, f)) in rows.iter().zip(frames()) {
            assert_eq!(r.t_us, t - 1_000_000);
            assert_eq!(r.frame, f);
            assert_eq!(r.dir, Dir::Rx); // candump 은 방향을 담지 않는다
        }
    }

    #[test]
    fn reads_foreign_lines() {
        // can-utils: 오류 프레임 · 원격 프레임은 건너뜀, 소문자 16진
        let log = "(0.100000) can0 123#deadbeef\n(0.200000) can0 20000080#0000000000000000\n(0.300000) can0 123#R\n";
        let (rows, skipped) = parse(Format::Candump, log);
        assert_eq!(rows.len(), 1);
        assert_eq!(skipped, 2);
        assert_eq!(rows[0].frame.payload(), &[0xDE, 0xAD, 0xBE, 0xEF]);
        // ASC: 기호 이름이 있는 FD 줄, 10 진 base, 오류 프레임 줄
        let asc = "date Sun Nov 29 13:14:02.000 2026\nbase dec  timestamps absolute\n   0.5 1 291 Rx d 2 01 02\n   0.6 1 ErrorFrame\n   0.7 CANFD 2 Tx 672 Engine 1 0 9 12 1 2 3 4 5 6 7 8 9 10 11 12 0 0 3000 0\n";
        let (rows, skipped) = parse(Format::Asc, asc);
        assert_eq!(skipped, 0, "{rows:?}");
        assert_eq!(rows.len(), 3);
        assert_eq!((rows[0].frame.id, rows[0].ch.as_str()), (291, "CAN1"));
        assert_eq!((rows[1].dir, rows[1].ch.as_str(), rows[1].t_us), (Dir::Err, "CAN1", 100_000));
        assert_eq!((rows[2].frame.id, rows[2].frame.len, rows[2].dir), (672, 12, Dir::Tx));
        assert_eq!(rows[2].t_us, 200_000);
    }

    /// 표시 줄: CSV 는 ERR · LOST 를 그대로 되읽고, ASC 는 ErrorFrame, candump 은 쓰지 않는다.
    #[test]
    fn marker_rows() {
        use crate::log::{lost_frame, ErrInfo};
        let e = ErrInfo { kind: 3, phase: 0, tec: 128, rec: 0 };
        let mut w = LogWriter::new(Format::Csv, 0, 0);
        let mut text = w.header();
        text += &w.line(1_000, "CAN1", Dir::Err, &e.frame());
        text += &w.line(2_000, "CAN1", Dir::Lost, &lost_frame(7));
        let (rows, skipped) = parse(Format::Csv, &text);
        assert_eq!(skipped, 0, "{text}");
        assert_eq!((rows[0].dir, ErrInfo::unpack(rows[0].frame.id)), (Dir::Err, e));
        assert_eq!((rows[1].dir, rows[1].frame.id), (Dir::Lost, 7));
        let mut w = LogWriter::new(Format::Asc, 0, 0);
        assert!(w.line(1_000, "CAN1", Dir::Err, &e.frame()).ends_with("1 ErrorFrame\n"));
        assert_eq!(w.line(1_000, "CAN1", Dir::Lost, &lost_frame(7)), "");
        let mut w = LogWriter::new(Format::Candump, 0, 0);
        assert_eq!(w.line(1_000, "CAN1", Dir::Err, &e.frame()), "");
    }

    #[test]
    fn date_and_secs() {
        assert_eq!(asc_date(0), "Thu Jan 01 00:00:00.000 1970");
        assert_eq!(asc_date(1_764_421_442_123_000), "Sat Nov 29 13:04:02.123 2025");
        assert_eq!(parse_secs("12.5"), Some(12_500_000));
        assert_eq!(parse_secs("0.000001"), Some(1));
        assert_eq!(secs(12_000_345), "12.000345");
        assert_eq!(parse_secs("x"), None);
    }
}
