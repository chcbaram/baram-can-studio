//! 송신 목록 한 줄. 원본: `tab/tab_can.py` 의 송신 표 (Sel, ID, Ext.ID, FD, BRS, DLC, Data).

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
    fn rejects() {
        assert_eq!(TxLine { id_hex: "800".into(), ..Default::default() }.to_frame(), Err(TxError::IdRange));
        assert_eq!(TxLine { dlc: 9, ..Default::default() }.to_frame(), Err(TxError::DlcRange));
        assert_eq!(parse_hex("0G"), None);
        assert_eq!(parse_hex("0102 a"), Some(alloc::vec![1, 2, 0xA]));
    }
}
