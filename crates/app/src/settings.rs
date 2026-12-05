//! 저장하는 설정. eframe persistence 로 앱 종료 시 저장된다.
//! 원본은 config.ini 와 송신 목록 파일을 따로 썼다.

use baram_can_core::bittiming;
use baram_can_core::signal::Db;
use baram_can_core::txlist::TxLine;
use baram_can_proto::can::{Bitrate, Filter, FilterType, FrameFormat, IdType, Mode, OpenOpt};
use baram_can_proto::timing::{Phase, Tdc, Timing, TimingConst};
use serde::{Deserialize, Serialize};

pub const KEY: &str = "baram-can-studio";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// 화면 언어 코드 (`i18n::LANGS`: en · ko).
    pub lang: String,
    pub theme: String,
    pub font_px: f32,
    /// 장치 목록에 모든 USB 시리얼 포트를 보여 준다 (끄면 알려진 장치만: stm32g4-fdcan VID/PID).
    /// VID/PID 가 다른 보드나 USB-시리얼 변환기를 시험할 때 켠다.
    pub show_all_ports: bool,
    /// 장치 목록에서 마지막으로 고른 포트.
    pub last_port: String,
    /// 채널 설정. 장치 경로(`port`)로 찾는다. 한 번 붙였던 장치는 다시 붙일 때 이름 · 설정을 되살린다.
    pub channels: Vec<ChCfg>,
    /// 기록(Trace)에 남길 최대 줄 수. 넘으면 오래된 것부터 버린다. 한 줄 ≈ 110 바이트 (100 만 줄 ≈ 110 MB).
    /// 예전 이름 `rx_max`(기본 1 만)는 읽지 않는다 — 기본값을 새로 쓰려고 이름을 바꿨다.
    pub trace_rows: usize,
    pub auto_scroll: bool,
    /// 수신 표 보기: false 면 Trace(시간 순), true 면 By ID(ID 마다 한 줄).
    pub by_id: bool,
    /// 보드 timestamp 열 (Frame.timestamp, 지금 펌웨어는 ms 아래 16비트).
    pub show_hw_ts: bool,
    /// 트레이스에 버스 오류 · 놓친 프레임 줄 (기본 켬).
    pub show_marks: bool,
    /// 기록 필터 표의 줄들 (`baram_can_core::capfilter::Row`, 켠 줄만 규칙) 과 전체 켬. 채널은 이름으로 적는다.
    pub capture_rows: Vec<baram_can_core::capfilter::Row>,
    pub capture_on: bool,
    /// 트레이스 기록 순번(Seq) 열 (기본 숨김).
    pub show_seq: bool,
    pub show_log: bool,
    /// 송신 패널 보이기.
    pub show_tx: bool,
    pub tx_lines: Vec<TxLine>,
    /// 신호 정의 (DBC 에서 불러온 것 + 편집기로 고친 것).
    pub signals: Db,
    /// 신호 창 보이기.
    pub show_signals: bool,
    /// 그래프에 올린 신호.
    pub graph_keys: Vec<crate::app::graph::SigKey>,
    pub show_graph: bool,
    /// 그래프를 별도 창으로 뗐다.
    pub graph_detached: bool,
    /// 그래프 시간 구간 (초, 0 이면 전부).
    pub graph_window: f64,
    /// 외부 제어(`baram-can-studio ctl`) 허용.
    pub control: bool,
    /// 펌웨어 업데이트를 파일에서 (아니면 GitHub 릴리스). 지난번 고른 것을 기억한다 (인터넷 없는 곳).
    pub fw_from_file: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lang: "en".into(),
            theme: "dark".into(),
            font_px: 14.0,
            show_all_ports: false,
            last_port: String::new(),
            channels: Vec::new(),
            trace_rows: 1_000_000,
            auto_scroll: true,
            by_id: false,
            show_hw_ts: false,
            show_marks: true,
            capture_rows: Vec::new(),
            capture_on: false,
            show_seq: false,
            show_log: true,
            show_tx: true,
            tx_lines: vec![TxLine::default()],
            signals: Db::default(),
            show_signals: false,
            graph_keys: Vec::new(),
            // 그래프는 신호를 처음 올릴 때 켜진다 (처음 화면은 단순하게)
            show_graph: false,
            graph_detached: false,
            graph_window: 10.0,
            control: true,
            fw_from_file: false,
        }
    }
}

impl Settings {
    /// 저장된 채널 설정을 고친다 (없으면 더한다).
    pub fn remember(&mut self, cfg: &ChCfg) {
        match self.channels.iter_mut().find(|c| c.port == cfg.port) {
            Some(c) => *c = cfg.clone(),
            None => self.channels.push(cfg.clone()),
        }
    }
}

/// 채널(장치) 하나의 설정: 이름, CAN 열기 옵션, 하드웨어 필터.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ChCfg {
    /// 장치 경로. 예) /dev/cu.usbmodem1412102, COM5
    pub port: String,
    /// 화면에 보이는 이름. 예) CAN1
    pub alias: String,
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
    /// 자동 재전송 (ACK 를 못 받거나 중재에 지면 다시 보낸다). 끄면 한 번만 (one-shot).
    /// CAN 규격 · 다른 도구의 기본은 켜짐. 장치가 고를 수 있을 때만 쓴다 (`Caps::open_flags`).
    pub retransmit: bool,
    /// bus-off 가 되면 알아서 다시 버스로 돌아온다. 끄면 버스를 다시 열 때까지 빠져 있다.
    pub bus_off_auto: bool,
    /// 표에 없는 비트레이트 (bit/s, 0 이면 `nominal` 표 값) · 샘플 포인트 (‰, 0 이면 기본).
    /// 장치가 비트 타이밍을 받을 때만 (`Caps::timing`). 하나라도 정하면 앱이 계산해 보낸다
    pub nominal_bps: u32,
    pub nominal_sp: u16,
    pub data_bps: u32,
    pub data_sp: u16,
}

impl Default for ChCfg {
    fn default() -> Self {
        Self {
            port: String::new(),
            alias: "CAN1".into(),
            mode: 0,
            fd: true,
            brs: true,
            nominal: Bitrate::M1 as u8,
            data: Bitrate::M5 as u8,
            filter_range: false,
            filter_ext: false,
            filter_id1: "0".into(),
            filter_id2: "0".into(),
            retransmit: true,
            bus_off_auto: true,
            nominal_bps: 0,
            nominal_sp: 0,
            data_bps: 0,
            data_sp: 0,
        }
    }
}

impl ChCfg {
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
            retransmit: self.retransmit,
            manual_recovery: !self.bus_off_auto,
            // 정밀 수신은 백엔드가 장치를 보고 켠다
            rx2: false,
            timing: None,
        }
    }

    /// 쓸 비트레이트 (bit/s): 직접 넣은 값, 없으면 표 값.
    pub fn bitrate(&self, data: bool) -> u32 {
        let (bps, i) = if data { (self.data_bps, self.data) } else { (self.nominal_bps, self.nominal) };
        if bps > 0 {
            bps
        } else {
            Bitrate::ALL[(i as usize).min(7)].bps()
        }
    }

    /// 비트레이트나 샘플 포인트를 직접 정했다 (표 그대로가 아님).
    pub fn custom_timing(&self) -> bool {
        self.nominal_bps > 0 || self.nominal_sp > 0 || (self.fd && self.brs && (self.data_bps > 0 || self.data_sp > 0))
    }

    /// 장치 범위로 계산한 비트 타이밍 (직접 정했을 때만, 아니면 None = 장치의 표로 연다).
    /// 못 만들면 Err (어느 구간 · 무엇을 원했는지).
    pub fn timing(&self, tc: Option<&TimingConst>) -> Result<Option<Timing>, String> {
        let Some(tc) = tc.filter(|_| self.custom_timing()) else { return Ok(None) };
        let phase = |data: bool, sp: u16| {
            let br = self.bitrate(data);
            let lim = if data { &tc.data } else { &tc.nominal };
            bittiming::calc(tc.clock, br, sp, data, lim).map(|c| c.phase).ok_or_else(|| {
                let sp = if sp == 0 { "auto".to_string() } else { format!("{:.1}%", sp as f32 / 10.0) };
                format!(
                    "{} {} @ {sp}: not possible with this device",
                    if data { "data" } else { "nominal" },
                    rate_label(br)
                )
            })
        };
        let nominal = phase(false, self.nominal_sp)?;
        // data 구간을 쓰지 않으면(FD+BRS 가 아님) 장치가 받는 아무 값이나 (nominal 과 같은 속도로 시도, 안 되면 최소값)
        let data = if self.fd && self.brs {
            phase(true, self.data_sp)?
        } else {
            let l = &tc.data;
            bittiming::calc(tc.clock, self.bitrate(true), 0, true, l).map(|c| c.phase).unwrap_or(Phase {
                brp: l.brp_min.max(1),
                seg1: l.tseg1_min.max(1),
                seg2: l.tseg2_min.max(1),
                sjw: 1,
            })
        };
        Ok(Some(Timing { nominal, data, tdc: Tdc::Auto }))
    }

    /// (기본 속도, 데이터 속도) bps. BRS 가 아니면 데이터 속도도 기본 속도.
    /// 버스 부하 계산용 (nominal, data) bit/s: 직접 넣은 비트레이트도.
    pub fn rates_bps(&self) -> (u32, u32) {
        let n = self.bitrate(false);
        (n, if self.fd && self.brs { self.bitrate(true) } else { n })
    }

    pub fn filter(&self) -> Option<Filter> {
        Some(Filter {
            ftype: if self.filter_range { FilterType::Range } else { FilterType::Mask },
            id_type: if self.filter_ext { IdType::Ext } else { IdType::Std },
            id1: hex(&self.filter_id1)?,
            id2: hex(&self.filter_id2)?,
        })
    }

    pub fn set_filter(&mut self, f: &Filter) {
        self.filter_range = f.ftype == FilterType::Range;
        self.filter_ext = f.id_type == IdType::Ext;
        self.filter_id1 = format!("{:X}", f.id1);
        self.filter_id2 = format!("{:X}", f.id2);
    }

    /// 짧게 보여 줄 장치 이름. 경로의 마지막 부분.
    pub fn port_short(&self) -> &str {
        self.port.rsplit(['/', '\\']).next().unwrap_or(&self.port)
    }
}

/// 16진 글자. 앞의 `0x` 는 있어도 된다.
fn hex(s: &str) -> Option<u32> {
    let s = s.trim();
    let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    u32::from_str_radix(s, 16).ok()
}

/// 이 ID 종류의 모든 비트 (표준 11 비트, 확장 29 비트).
fn id_bits(t: IdType) -> u32 {
    if t == IdType::Ext {
        0x1FFF_FFFF
    } else {
        0x7FF
    }
}

/// 모두 받는 필터는 종류와 상관없이 하나로 본다 (보드가 돌려주는 종류가 다를 수 있어서).
pub fn same_filter(a: &Filter, b: &Filter) -> bool {
    let all = |f: &Filter| f.ftype == FilterType::Mask && f.id2 & id_bits(f.id_type) == 0;
    (all(a) && all(b)) || a == b
}

/// ID 를 종류에 맞는 자리수로 (표준 3, 확장 8).
fn id_hex(t: IdType, v: u32) -> String {
    if t == IdType::Ext {
        format!("0x{v:08X}")
    } else {
        format!("0x{v:03X}")
    }
}

/// 필터 한 줄 요약: 무엇을 받는지 사람 말로. 보드는 다른 ID 종류는 모두 받으므로 그것도 덧붙인다.
pub fn filter_summary(f: &Filter, t: &crate::i18n::Tr) -> String {
    let full = id_bits(f.id_type);
    let kind = if f.id_type == IdType::Ext { "EXT" } else { "STD" };
    let other = if f.id_type == IdType::Ext { "STD" } else { "EXT" };
    let h = |v: u32| id_hex(f.id_type, v);
    let main = match f.ftype {
        FilterType::Mask => {
            let m = f.id2 & full;
            let v = f.id1 & m;
            let free = !m & full;
            if m == 0 {
                return t.flt_all.to_string();
            } else if m == full {
                (t.flt_one)(kind, &h(v))
            } else if free & (free + 1) == 0 {
                // 마스크가 위쪽 비트만 (아래가 모두 자유): 연속된 범위
                (t.flt_range)(kind, &h(v), &h(v | free))
            } else {
                (t.flt_expr)(kind, &h(m), &h(v))
            }
        }
        FilterType::Range => {
            let (a, b) = (f.id1 & full, f.id2 & full);
            if a > b {
                return t.flt_none.to_string();
            }
            (t.flt_range)(kind, &h(a), &h(b))
        }
    };
    format!("{main}{}", (t.flt_other)(other))
}

/// 비트레이트 글자: 표에 있는 값이면 그 이름(500K), 아니면 k · M 으로 (83.333K, 800K).
pub fn rate_label(bps: u32) -> String {
    if let Some(b) = Bitrate::ALL.iter().find(|b| b.bps() == bps) {
        return b.label().to_string();
    }
    let (v, u) = if bps >= 1_000_000 { (bps as f64 / 1e6, "M") } else { (bps as f64 / 1e3, "K") };
    let s = format!("{v:.3}");
    format!("{}{u}", s.trim_end_matches('0').trim_end_matches('.'))
}

/// `800K` · `1M` · `83.333K` · `500000` → bit/s.
pub fn parse_rate(s: &str) -> Option<u32> {
    let s = s.trim();
    let (num, mul) = match s.char_indices().last()? {
        (i, 'k' | 'K') => (&s[..i], 1e3),
        (i, 'm' | 'M') => (&s[..i], 1e6),
        _ => (s, 1.0),
    };
    let v = num.trim().parse::<f64>().ok()? * mul;
    (1.0..=20e6).contains(&v).then_some(v.round() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(ftype: FilterType, ext: bool, id1: u32, id2: u32) -> Filter {
        Filter { ftype, id_type: if ext { IdType::Ext } else { IdType::Std }, id1, id2 }
    }

    #[test]
    fn summary_reads_like_people_say() {
        let t = crate::i18n::tr("en");
        let m = FilterType::Mask;
        assert_eq!(filter_summary(&f(m, false, 0, 0), t), "All IDs pass");
        assert_eq!(filter_summary(&f(m, false, 0x123, 0x7FF), t), "Only STD 0x123 · EXT IDs: all pass");
        assert_eq!(filter_summary(&f(m, false, 0x100, 0x700), t), "Only STD 0x100–0x1FF · EXT IDs: all pass");
        assert_eq!(
            filter_summary(&f(m, false, 0x101, 0x701), t),
            "Only STD IDs with ID & 0x701 = 0x101 · EXT IDs: all pass"
        );
        assert_eq!(
            filter_summary(&f(FilterType::Range, true, 0x18DA_0000, 0x18DA_FFFF), t),
            "Only EXT 0x18DA0000–0x18DAFFFF · STD IDs: all pass"
        );
        assert_eq!(filter_summary(&f(FilterType::Range, false, 0x200, 0x100), t), "Nothing passes (From > To)");
    }

    #[test]
    fn hex_and_same() {
        assert_eq!(hex(" 0x1F "), Some(0x1F));
        assert_eq!(hex("7ff"), Some(0x7FF));
        assert_eq!(hex("zz"), None);
        let all_std = f(FilterType::Mask, false, 0, 0);
        let all_ext = f(FilterType::Mask, true, 5, 0);
        assert!(same_filter(&all_std, &all_ext));
        assert!(!same_filter(&all_std, &f(FilterType::Mask, false, 0x100, 0x700)));
    }

    #[test]
    fn rate_text() {
        assert_eq!(rate_label(500_000), "500K");
        assert_eq!(rate_label(83_333), "83.333K");
        assert_eq!(rate_label(8_000_000), "8M");
        assert_eq!(parse_rate("800K"), Some(800_000));
        assert_eq!(parse_rate("83.333k"), Some(83_333));
        assert_eq!(parse_rate("1M"), Some(1_000_000));
        assert_eq!(parse_rate("x"), None);
    }
}
