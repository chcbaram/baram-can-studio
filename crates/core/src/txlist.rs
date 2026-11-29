//! 송신 목록 한 줄. 원본: `tab/tab_can.py` 의 송신 표 (Sel, ID, Ext.ID, FD, BRS, DLC, Data).
//!
//! 파일 형식(`to_csv` · `from_csv`)은 원본 `can_send.csv` 와 같은 7 열에 `Ch,Cycle` 을 덧붙인 것.
//! 원본은 앞 7 열만 읽으므로 서로 파일을 열 수 있다.

use alloc::string::String;
use alloc::vec::Vec;
use baram_can_proto::can::{dlc_to_len, Frame, FrameFormat, IdType};
use baram_can_proto::CodecError;

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct TxLine {
    pub selected: bool,
    /// 보낼 채널의 이름 (예: "CAN1"). 채널 번호는 실행할 때마다 바뀌므로 이름으로 저장한다.
    pub ch: String,
    /// 16진 문자열 그대로 보관한다 (편집 중인 값을 잃지 않게).
    pub id_hex: String,
    pub ext: bool,
    pub fd: bool,
    pub brs: bool,
    /// DLC 코드 0~15.
    pub dlc: u8,
    /// "01 02 03" 형식.
    pub data_hex: String,
    /// 주기 송신 간격(ms). 0 이면 손으로만 보낸다.
    pub cycle_ms: u32,
}

impl Default for TxLine {
    fn default() -> Self {
        Self {
            selected: true,
            ch: String::from("CAN1"),
            id_hex: String::from("123"),
            ext: false,
            fd: false,
            brs: false,
            dlc: 8,
            data_hex: String::from("00 00 00 00 00 00 00 00"),
            cycle_ms: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TxError {
    BadId,
    IdRange,
    BadData,
    DlcRange,
    Codec(CodecError),
}

impl TxLine {
    /// 원본 동작: DLC 가 정한 길이만큼 보내고, 데이터가 모자라면 0 으로 채운다.
    pub fn to_frame(&self) -> Result<Frame, TxError> {
        let id = u32::from_str_radix(self.id_hex.trim().trim_start_matches("0x"), 16).map_err(|_| TxError::BadId)?;
        let id_type = if self.ext { IdType::Ext } else { IdType::Std };
        let max_id = if self.ext { 0x1FFF_FFFF } else { 0x7FF };
        if id > max_id {
            return Err(TxError::IdRange);
        }
        let format = match (self.fd, self.brs) {
            (false, _) => FrameFormat::Classic,
            (true, false) => FrameFormat::FdNoBrs,
            (true, true) => FrameFormat::FdBrs,
        };
        if !self.fd && self.dlc > 8 {
            return Err(TxError::DlcRange);
        }
        let len = dlc_to_len(self.dlc) as usize;
        let mut bytes = parse_hex(&self.data_hex).ok_or(TxError::BadData)?;
        bytes.resize(len, 0);
        let mut f = Frame::new(id, id_type, format, &bytes).map_err(TxError::Codec)?;
        f.dlc = self.dlc;
        f.len = len as u8;
        Ok(f)
    }
}

/// 파일 머리 줄. 앞 7 열은 원본과 같다.
pub const CSV_HEADER: &str = "Sel,ID,Ext.ID,FD,BRS,DLC,Data,Ch,Cycle";

/// 송신 목록을 CSV 로. 데이터에는 쉼표가 없으므로 따옴표를 쓰지 않는다.
pub fn to_csv(lines: &[TxLine]) -> String {
    let b = |v: bool| if v { "True" } else { "False" };
    let mut s = String::from(CSV_HEADER);
    s.push('\n');
    for l in lines {
        let row = alloc::format!(
            "{},{},{},{},{},{},{},{},{}\n",
            b(l.selected),
            l.id_hex.trim(),
            b(l.ext),
            b(l.fd),
            b(l.brs),
            l.dlc,
            l.data_hex.trim().replace(',', " "),
            l.ch.trim().replace(',', " "),
            l.cycle_ms
        );
        s.push_str(&row);
    }
    s
}

/// CSV 를 읽는다. 원본 파일(7 열)도 읽는다: 없는 Ch 는 "CAN1", Cycle 은 0.
/// 틀린 줄은 건너뛰고, 건너뛴 줄 번호(1 부터, 머리 줄 포함)를 함께 돌려준다.
pub fn from_csv(text: &str) -> (Vec<TxLine>, Vec<usize>) {
    let mut out = Vec::new();
    let mut bad = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim_end_matches('\r');
        if i == 0 || line.trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split(',').map(str::trim).collect();
        let flag = |s: &str| match s {
            "True" | "true" | "1" => Some(true),
            "False" | "false" | "0" => Some(false),
            _ => None,
        };
        let parsed = (|| {
            Some(TxLine {
                selected: flag(f.first()?)?,
                id_hex: String::from(*f.get(1)?),
                ext: flag(f.get(2)?)?,
                fd: flag(f.get(3)?)?,
                brs: flag(f.get(4)?)?,
                dlc: f.get(5)?.parse::<u8>().ok().filter(|d| *d <= 15)?,
                data_hex: String::from(f.get(6).copied().unwrap_or("")),
                ch: String::from(f.get(7).copied().filter(|c| !c.is_empty()).unwrap_or("CAN1")),
                cycle_ms: f.get(8).and_then(|c| c.parse().ok()).unwrap_or(0),
            })
        })();
        match parsed {
            Some(l) => out.push(l),
            None => bad.push(i + 1),
        }
    }
    (out, bad)
}

/// "01 2 a0" 같은 공백 구분 16진. 공백 없는 "0102A0" 도 받는다.
pub fn parse_hex(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for tok in s.split_whitespace() {
        if tok.len() <= 2 {
            out.push(u8::from_str_radix(tok, 16).ok()?);
        } else {
            if tok.len() % 2 != 0 {
                return None;
            }
            for i in (0..tok.len()).step_by(2) {
                out.push(u8::from_str_radix(tok.get(i..i + 2)?, 16).ok()?);
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_to_dlc() {
        let line = TxLine { dlc: 9, fd: true, data_hex: "01 02".into(), ..Default::default() };
        let f = line.to_frame().unwrap();
        assert_eq!(f.len, 12);
        assert_eq!(&f.payload()[..3], &[1, 2, 0]);
    }

    #[test]
    fn csv_round_trip_and_original() {
        let a = TxLine { id_hex: "7DF".into(), cycle_ms: 100, ch: "CAN2".into(), ..Default::default() };
        let b = TxLine { selected: false, ext: true, fd: true, brs: true, dlc: 9, ..Default::default() };
        let (back, bad) = from_csv(&to_csv(&[a.clone(), b.clone()]));
        assert!(bad.is_empty());
        assert_eq!(back, [a, b]);
        // 원본 fdcan-gui 의 can_send.csv (7 열, 데이터 비어 있음)
        let orig = "Sel,ID,Ext.ID,FD,BRS,DLC,Data\r\nTrue,122,True,False,False,8,\r\nxx,1\r\n";
        let (l, bad) = from_csv(orig);
        assert_eq!(l.len(), 1);
        assert_eq!(
            (l[0].id_hex.as_str(), l[0].ext, l[0].dlc, l[0].ch.as_str(), l[0].cycle_ms),
            ("122", true, 8, "CAN1", 0)
        );
        assert_eq!(bad, [3]);
    }

    #[test]
    fn rejects() {
        assert_eq!(TxLine { id_hex: "800".into(), ..Default::default() }.to_frame(), Err(TxError::IdRange));
        assert_eq!(TxLine { dlc: 9, ..Default::default() }.to_frame(), Err(TxError::DlcRange));
        assert_eq!(parse_hex("0G"), None);
        assert_eq!(parse_hex("0102 a"), Some(alloc::vec![1, 2, 0xA]));
    }
}
