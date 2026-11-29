//! 저장하는 설정. eframe persistence 로 앱 종료 시 저장된다.
//! 원본은 config.ini 와 송신 목록 파일을 따로 썼다.

use baram_can_core::txlist::TxLine;
use baram_can_proto::can::{Bitrate, FilterType, FrameFormat, IdType, Mode, OpenOpt};
use serde::{Deserialize, Serialize};

pub const KEY: &str = "baram-can-studio";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: String,
    pub font_px: f32,
    pub only_fdcan: bool,
    pub last_port: String,
    /// 0 NORMAL, 1 MONITOR, 2 LOOPBACK
    pub mode: u8,
    pub fd: bool,
    pub brs: bool,
    pub nominal: u8,
    pub data: u8,
    pub filter_range: bool,
    pub filter_ext: bool,
    pub filter_id1: String,
    pub filter_id2: String,
    pub rx_max: usize,
    pub auto_scroll: bool,
    pub repeat_ms: u32,
    pub tx_lines: Vec<TxLine>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "mono".into(),
            font_px: 14.0,
            only_fdcan: true,
            last_port: String::new(),
            mode: 0,
            fd: true,
            brs: true,
            nominal: Bitrate::M1 as u8,
            data: Bitrate::M5 as u8,
            filter_range: false,
            filter_ext: false,
            filter_id1: "0".into(),
            filter_id2: "0".into(),
            rx_max: 10_000,
            auto_scroll: true,
            repeat_ms: 100,
            tx_lines: vec![TxLine::default()],
        }
    }
}

impl Settings {
    pub fn open_opt(&self) -> OpenOpt {
        OpenOpt {
            mode: match self.mode {
                1 => Mode::Monitor,
                2 => Mode::Loopback,
                _ => Mode::Normal,
            },
            frame: match (self.fd, self.brs) {
                (false, _) => FrameFormat::Classic,
                (true, false) => FrameFormat::FdNoBrs,
                (true, true) => FrameFormat::FdBrs,
            },
            baud: Bitrate::ALL[(self.nominal as usize).min(Bitrate::M1 as usize)],
            baud_data: Bitrate::ALL[(self.data as usize).min(7)],
        }
    }

    pub fn filter(&self) -> Option<baram_can_proto::can::Filter> {
        Some(baram_can_proto::can::Filter {
            ftype: if self.filter_range { FilterType::Range } else { FilterType::Mask },
            id_type: if self.filter_ext { IdType::Ext } else { IdType::Std },
            id1: u32::from_str_radix(self.filter_id1.trim(), 16).ok()?,
            id2: u32::from_str_radix(self.filter_id2.trim(), 16).ok()?,
        })
    }
}
