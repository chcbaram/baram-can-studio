//! 화면. 배치는 `docs/40-ui-design.md` 3절.
//!
//! ```text
//! ┌ 메뉴: File · Channel · View · Help ──────────────────────────────────┐
//! ├ 장치 목록 · Scan · Add ──────────────────────────────────────────────┤
//! │ 왼쪽: 채널 목록       │ 가운데 위: 송수신 기록 (모든 채널, Ch 열)     │
//! │       고른 채널 설정  │ 가운데 아래: 송신 목록 (줄마다 채널)          │
//! ├ 아래: 로그 (View > Log panel) ───────────────────────────────────────┤
//! └ 상태 줄: 채널별 상태 · RX/TX 수 ─────────────────────────────────────┘
//! ```
//!
//! 장치 하나 = 채널 하나. 채널마다 작업 스레드가 따로 돈다 (`backend::spawn_worker`).

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use baram_can_core::fmt;
use baram_can_core::fmt::Finder;
use baram_can_core::log::{Dir, MsgLog};
use baram_can_core::logfile::{Format, LogWriter};
use baram_can_core::stats::{IdStat, Key};
use baram_can_core::txlist::TxLine;
use baram_can_proto::boot::VersionResp;
use baram_can_proto::can::{dlc_to_len, Bitrate, Filter, FilterType, Frame, IdType, OpenOpt};
use baram_can_proto::dev::DevInfo;
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use std::io::Write as _;

use crate::backend::{self, BusState, BusStatus, Caps, ChId, Event, EventBus, Job, Lvl, Target};
mod capture_ui;
mod ctl_api;
mod fw_ui;
pub mod graph;
mod graph_view;
mod replay_ui;
mod signals;
mod tx_edit;

use crate::dev;
use crate::i18n::{self, Tr};
use crate::recorder::Shared;
use crate::settings::{ChCfg, Settings, KEY};
use crate::theme::{self, Tone};

const MODES: [&str; 3] = ["NORMAL", "MONITOR", "LOOPBACK"];

/// 장치 목록 다시 읽기.
const KEY_SCAN: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::F5);
/// 수신 표 일시정지 / 다시 시작 (글자 입력 칸에 있지 않을 때만).
const KEY_PAUSE: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::Space);
/// By ID 보기에서 바뀐 바이트를 강조하는 시간.
const CHANGED_HOLD_US: u64 = 1_000_000;
/// 뽑혀서 끊긴 장치에 다시 붙어 보는 간격.
const RETRY: std::time::Duration = std::time::Duration::from_secs(1);
/// Trace 메뉴 > Max rows 에서 고를 수 있는 기록 줄 수.
const TRACE_ROWS: [(usize, &str); 3] = [(100_000, "100,000"), (1_000_000, "1,000,000"), (5_000_000, "5,000,000")];

/// 고른 송신 줄 보내기. macOS 는 Cmd, 나머지는 Ctrl.
const KEY_SEND: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Enter);

fn lvl_tone(l: Lvl) -> Tone {
    match l {
        Lvl::Info => Tone::Normal,
        Lvl::Step => Tone::Info,
        Lvl::Ok => Tone::Ok,
        Lvl::Warn => Tone::Warn,
        Lvl::Err => Tone::Err,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChState {
    Connecting,
    Online,
    Offline,
}

/// 붙인 장치 하나.
struct Channel {
    id: ChId,
    cfg: ChCfg,
    target: Target,
    jobs: Sender<Job>,
    state: ChState,
    caps: Caps,
    version: Option<Box<VersionResp>>,
    /// 판 2 장치 정보 (모델 · 고유 번호 · 프로토콜 판).
    info: Option<Box<DevInfo>>,
    can_open: bool,
    /// 보드에 지금 걸려 있는 하드웨어 필터 (열 때 · 적용할 때 보드에서 다시 읽은 것). 화면의 칸과 다르면 "적용 안 됨".
    hw_filter: Option<Filter>,
    /// 자동 다시 연결: 장치가 뜻하지 않게 끊겼다 (뽑힘). 다시 생기면 붙는다.
    auto: bool,
    /// 끊기기 전에 버스가 열려 있었다. 다시 붙으면 같은 설정으로 연다.
    reopen: bool,
    /// 사용자가 Disconnect 를 눌렀다 (이번 끊김은 자동으로 다시 붙지 않는다).
    manual_off: bool,
    /// 다음 자동 다시 연결 시도 시각.
    retry_at: Option<std::time::Instant>,
    /// 버스 상태 (`Caps::bus_state` 인 장치가 열려 있을 때만).
    bus: Option<BusStatus>,
    /// 펌웨어 업데이트 진행 (창을 닫아도 남는다).
    fw: Option<fw_ui::FwRun>,
    /// 장치가 센 수 · 놓친 수 (`Caps::rx2`, 버스를 연 뒤로).
    stat: Option<baram_can_proto::rx2::Stat>,
    /// 연 뒤 장치에서 되읽은 비트 타이밍 (`Caps::timing`).
    timing: Option<baram_can_proto::timing::Timing>,
}

impl Channel {
    fn job(&self, j: Job) {
        let _ = self.jobs.send(j);
    }

    /// 버스 열기: 저장된 하드웨어 필터도 같이 (장치가 필터를 지원하면 연 뒤에 보낸다).
    /// 비트레이트 · 샘플 포인트를 직접 정했으면 장치 범위로 계산한다 (못 만들면 Err).
    fn open_job(&self) -> Result<Job, String> {
        let timing = self.cfg.timing(self.caps.timing.as_ref())?;
        Ok(Job::CanOpen(OpenOpt { timing, ..self.cfg.open_opt() }, self.cfg.filter()))
    }

    /// (장치가 살아 있나, 상태 글자, 색). 열려 있으면 버스 상태가 나쁠 때 그것을 보인다 (OPEN 대신).
    fn status(&self) -> (bool, &'static str, Tone) {
        // 펌웨어를 올리는 동안은 (보드가 다시 시작하며 끊겨도) UPDATING
        if self.fw.as_ref().is_some_and(|r| r.busy()) {
            return (true, "UPDATING", Tone::Info);
        }
        match (self.state, self.can_open) {
            (ChState::Connecting, _) => (false, "CONNECTING", Tone::Info),
            (ChState::Offline, _) => (false, "OFFLINE", Tone::Err),
            (ChState::Online, true) => match self.bus.map(|b| b.state) {
                None | Some(BusState::Active) => (true, "OPEN", Tone::Ok),
                Some(s @ (BusState::Warning | BusState::Passive)) => (true, s.label(), Tone::Warn),
                Some(s @ BusState::BusOff) => (true, s.label(), Tone::Err),
            },
            (ChState::Online, false) => (true, "CLOSED", Tone::Normal),
        }
    }

    /// 버스 상태 설명 (가리키면). 상태를 모르면 None.
    fn bus_tip(&self, t: &Tr) -> Option<String> {
        let b = self.bus.filter(|_| self.can_open)?;
        let last = b.last.map_or(t.none, |k| k.label());
        let i = b.state as usize;
        Some(format!(
            "{}  TEC {}  REC {}  ·  {} {last}\n{}",
            b.state.label(),
            b.tec,
            b.rec,
            t.last_error,
            t.bus_states[i]
        ))
    }

    fn bus_off(&self) -> bool {
        self.can_open && self.bus.is_some_and(|b| b.state == BusState::BusOff)
    }
}

pub struct App {
    s: Settings,
    bus: EventBus,
    events: Receiver<(ChId, Event)>,
    targets: Vec<Target>,
    sel_target: usize,
    channels: Vec<Channel>,
    sel_ch: Option<ChId>,
    next_id: ChId,
    /// 채널 번호 → 이름. 채널을 지워도 남겨서 기록 표의 지난 줄도 이름으로 보인다.
    names: HashMap<ChId, String>,
    /// 이름 고치는 칸. Enter 나 칸을 떠날 때 적용한다 (글자마다 바꾸면 송신 목록이 엉뚱한 채널을 따라간다).
    alias_edit: (ChId, String),
    log: Vec<(Lvl, String)>,
    /// 송수신 기록 (수신 스레드들과 같이 쓴다). ID 별 통계 · 일시정지도 여기에.
    rec: Shared,
    /// 화면 필터에 걸린 줄의 순번. 새로 들어온 줄만 검사한다.
    rows: RowCache,
    /// Find 칸 (ID 나 데이터 16진).
    find: String,
    /// 화면에서 숨긴 ID (ext, id). ID 목록 패널에서 고른다. 장치 필터(HW filter)와는 별개.
    hidden: BTreeSet<(bool, u32)>,
    /// `hidden` 을 바꿀 때마다 올린다 (필터 캐시를 새로 만들 때를 알려고).
    hidden_gen: u64,
    show_ids: bool,
    /// 신호 편집기 상태.
    editor: signals::Editor,
    /// 그래프 (메인 화면 · 별도 창이 같이 쓴다).
    gv: graph_view::SharedGraph,
    /// 기록 파일 리플레이 (열려 있으면 라이브 수신 대신 파일을 시간 축으로 본다).
    replay: Option<crate::replay::Replay>,
    /// By ID 에서 펼친 줄 (신호 값을 보임).
    expanded: BTreeSet<Key>,
    /// 송신 목록 줄마다의 실행 상태 (`s.tx_lines` 와 같은 순서 · 같은 길이). 저장하지 않는다.
    tx_rt: Vec<TxRt>,
    /// 오른쪽 편집 칸에서 고치는 송신 줄.
    tx_cur: Option<usize>,
    tx_edit: tx_edit::TxEdit,
    next_tx_key: u64,
    last_flush: Instant,
    theme_applied: (String, f32),
    show_about: bool,
    /// 펌웨어 업데이트 창.
    fw: Option<fw_ui::FwWin>,
    /// 실행한 뒤 창을 모니터 가운데로 옮겼다 (한 번만).
    centered: bool,
    /// 기록 필터 창 열림 · 연 뒤 첫 프레임 (가운데 위쪽에 놓는다).
    cap_win: bool,
    cap_place: bool,
    /// 개발용 캡처 (`BARAM_CAN_SCREENSHOT`). 있으면 화면을 저장하고 끝난다.
    shot: Option<dev::Shot>,
    /// 외부 제어 서버 (`baram-can-studio ctl`). 캡처 모드에서는 열지 않는다.
    ctl: Option<crate::ctl::Server>,
    /// 아래 패널들의 지난 화면 높이 (다른 패널의 최대를 셈할 때).
    panel_h: HashMap<&'static str, f32>,
    /// 지난 화면의 아래 패널 자리 높이 (창 크기가 바뀐 것을 알아채려고).
    prev_avail_h: f32,
    /// 아래 패널마다 사용자가 끌어서 정한 높이 (밀렸다가 자리가 생기면 여기로 돌아온다).
    panel_want: HashMap<&'static str, f32>,
    /// 아래 패널의 지난 화면 자리 (끄는 손잡이를 찾으려고).
    panel_top: HashMap<&'static str, egui::Rect>,
    /// 지금 사용자가 끄는 아래 패널.
    drag_panel: Option<&'static str>,
    /// 지금 끌기에 밀려 줄어든 아래 패널들.
    pushed: Vec<&'static str>,
    /// 이번 화면에 TRACE · 신호 창에서 마우스로 가리킨 것 (다음 화면 그래프가 강조한다).
    hover_plot: Option<graph::Highlight>,
    /// 트레이스 표에서 가리킨 줄의 번호 (보이는 목록 안 1 부터, By ID 는 메시지 번호). 다음 화면 도구 줄이 보인다.
    trace_hover: Option<usize>,
    /// 그래프 제목 줄을 눌러 TRACE · 신호 창에서 강조 중인 신호.
    focus_plot: Option<graph::SigKey>,
    /// 다음 화면에 By ID 를 그 줄로 스크롤한다 (누른 직후 한 번).
    focus_scroll: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut s: Settings = cc.storage.and_then(|st| eframe::get_value(st, KEY)).unwrap_or_default();
        let shot = dev::Shot::from_env();
        if shot.is_some() {
            // 캡처는 늘 같은 배치에서: 저장된 화면 상태(패널 크기 등)를 버린다
            cc.egui_ctx.memory_mut(|m| *m = Default::default());
        }
        if let Some(t) = shot.as_ref().and_then(|s| s.theme.clone()) {
            s.theme = t;
        }
        s.theme = theme::by_name(&s.theme).name.into();
        theme::install_fonts(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let rec = Shared::new(s.trace_rows);
        let gv = graph_view::SharedGraph::new(rec.clone(), i18n::tr(&s.lang));
        let (bus, events) = backend::event_bus(rec.clone(), move || ctx.request_repaint());
        let mut app = Self {
            rec,
            rows: RowCache::default(),
            find: String::new(),
            hidden: BTreeSet::new(),
            hidden_gen: 0,
            show_ids: false,
            editor: signals::Editor::default(),
            gv,
            replay: None,
            expanded: BTreeSet::new(),
            s,
            bus,
            events,
            targets: Vec::new(),
            sel_target: 0,
            channels: Vec::new(),
            sel_ch: None,
            next_id: 1,
            names: HashMap::new(),
            alias_edit: (0, String::new()),
            log: Vec::new(),
            tx_rt: Vec::new(),
            tx_cur: None,
            tx_edit: Default::default(),
            next_tx_key: 1,
            last_flush: Instant::now(),
            theme_applied: (String::new(), 0.0),
            show_about: false,
            fw: None,
            cap_win: false,
            cap_place: false,
            centered: false,
            shot,
            ctl: None,
            panel_h: HashMap::new(),
            prev_avail_h: 0.0,
            panel_want: HashMap::new(),
            panel_top: HashMap::new(),
            drag_panel: None,
            pushed: Vec::new(),
            hover_plot: None,
            trace_hover: None,
            focus_plot: None,
            focus_scroll: false,
        };
        app.scan();
        // 저장된 기록 필터 (틀린 규칙이면 걸지 않는다: 창에서 빨갛게 보인다)
        app.apply_capture_filter();
        app.apply_shot_options();
        if app.shot.is_none() {
            match crate::ctl::start(cc.egui_ctx.clone()) {
                Ok(s) => app.ctl = Some(s),
                Err(e) => app.logln(Lvl::Warn, format!("external control unavailable: {e}")),
            }
        }
        app
    }

    /// 개발용 캡처 옵션: 가짜 기록, 수신 표 보기.
    fn apply_shot_options(&mut self) {
        // 캡처에는 가상 장치만 (붙어 있는 실제 장치의 경로 · 일련번호가 찍히지 않게)
        if self.shot.is_some() {
            self.targets.retain(|t| t.kind == backend::Kind::Virtual);
            self.sel_target = 0;
        }
        let Some(shot) = &self.shot else { return };
        let (demo, view) = (shot.demo, shot.view.clone().unwrap_or_default());
        if let Some(f) = &shot.find {
            self.find = f.clone();
        }
        if let Some(f) = shot.font {
            self.s.font_px = f;
        }
        if let Some(n) = shot.tx {
            let motor =
                TxLine { id_hex: "210".into(), data_hex: "4C 1D 10 27 00 00 2D 0D".into(), ..Default::default() };
            let fd = TxLine {
                id_hex: "2A0".into(),
                fd: true,
                brs: true,
                dlc: 15,
                data_hex: baram_can_core::txlist::hex_spaced(&(0..64).collect::<Vec<u8>>()),
                ..Default::default()
            };
            self.s.tx_lines = vec![motor, fd];
            self.tx_cur = Some(n.saturating_sub(1));
            // 바이트 칸에서 마지막 바이트를 가리키는 모습 (목록 글자 칸이 그 자리로 밀려 보이는지)
            self.tx_edit.pin = Some((n.saturating_sub(1), 63));
        }
        if let Some(l) = &shot.lang {
            self.s.lang = l.clone();
        }
        self.show_about = shot.menu.as_deref().is_some_and(|m| m.eq_ignore_ascii_case("about"));
        self.editor.open = shot.menu.as_deref().is_some_and(|m| m.eq_ignore_ascii_case("editor"));
        if let Some(l) = shot.log {
            self.s.show_log = l;
        }
        let tx_shot = shot.tx.is_some();
        let graph_win = shot.graph_win;
        if shot.signals {
            self.s.show_signals = true;
            self.merge_dbc(signals::EXAMPLE_DBC, "example");
            // 그래프: 모터 속도 · 위치 · 엔진 회전수 (CAN1). 송신 편집 캡처면 편집 칸이 보이게 끈다
            self.s.show_graph = !tx_shot;
            self.s.graph_window = 10.0;
            // README 화면용 송신 예시 (설정에 저장된 줄 대신): OBD 차속 요청, MOTOR
            if !tx_shot {
                self.s.tx_lines = vec![
                    TxLine { id_hex: "7DF".into(), data_hex: "02 01 0D 00 00 00 00 00".into(), ..Default::default() },
                    TxLine {
                        id_hex: "210".into(),
                        data_hex: "4C 1D 10 27 00 00 2D 0D".into(),
                        cycle_ms: 100,
                        ..Default::default()
                    },
                ];
            }
            self.s.graph_detached = graph_win;
            let key = |id, sig: &str| graph::SigKey { ch: "CAN1".into(), ext: false, id, sig: sig.into() };
            self.s.graph_keys = vec![key(0x210, "speed"), key(0x210, "position"), key(0x100, "rpm")];
        }
        let Some(shot) = &self.shot else { return };
        self.s.by_id = view.starts_with("byid");
        self.show_ids = view.contains("+ids");
        self.s.show_seq = view.contains("+seq");
        if let Some(p) = shot.open.clone() {
            let (seek, zoom) = (shot.seek, shot.zoom);
            self.open_log_path(std::path::Path::new(&p));
            if let (Some(rp), Some(sec)) = (&mut self.replay, seek) {
                rp.seek(&mut self.rec.lock(), (sec * 1e6) as u64);
            }
            if let (Some(rp), Some((a, b))) = (&mut self.replay, zoom) {
                rp.view = Some(((a * 1e6) as u64, (b * 1e6) as u64));
            }
            return;
        }
        let Some(shot) = &self.shot else { return };
        if shot.virt {
            // 가상 장치를 모두 붙인다. 연결되면 drain_events 에서 연다.
            let virt: Vec<Target> = self.targets.iter().filter(|t| t.kind == backend::Kind::Virtual).cloned().collect();
            for t in virt {
                self.add_channel(t);
            }
            // 장치 칸도 가상 장치로 (붙어 있는 실제 장치 이름이 캡처에 찍히지 않게)
            if let Some(i) = self.targets.iter().rposition(|t| t.kind == backend::Kind::Virtual) {
                self.sel_target = i;
            }
        }
        if demo > 0 {
            self.demo_channels();
            let mut r = self.rec.lock();
            let marks = self.shot.as_ref().is_some_and(|s| s.marks);
            for (t, ch, dir, f) in dev::demo_frames_n(demo) {
                r.record(t, ch, dir, f);
                // _MARKS: 오류 줄 · 놓친 줄을 섞는다 (1.30 s · 1.35 s · 1.36 s 쯤)
                if marks && (t == 1_300_000 || t == 1_350_000) && ch == 1 {
                    let e = baram_can_core::log::ErrInfo { kind: 3, phase: 0, tec: 120, rec: 0 };
                    r.record(t + 500, 1, Dir::Err, e.frame());
                    if t == 1_350_000 {
                        r.record(t + 900, 1, Dir::Lost, baram_can_core::log::lost_frame(3));
                    }
                }
            }
        }
        // _FW=파일[:단계]: CAN1 의 펌웨어 업데이트 창
        if let Some(v) = self.shot.as_ref().and_then(|s| s.fw.clone()) {
            let (path, stage) = v.split_once(':').map_or((v.as_str(), None), |(p, s)| (p, Some(s)));
            self.open_fw(1);
            // `releases[:get]` 이면 창이 알아서 릴리스를 확인(하고 받는다): fw_dialog
            if path != "releases" {
                self.fw_load(path.into());
                if let Some(stage) = stage {
                    self.fw_demo(1, stage);
                }
            }
        }
        // _CAPTURE: 기록 필터를 걸고 창을 연다 (데모 기록을 만든 뒤라 버린 수는 예로)
        if let Some(rules) = self.shot.as_ref().and_then(|s| s.capture.clone()) {
            (self.s.capture_rows, self.s.capture_on) = (baram_can_core::capfilter::split_rows(&rules), true);
            self.open_capture_win();
            self.apply_capture_filter();
            let mut r = self.rec.lock();
            r.dropped.insert(1, 1234);
            r.dropped.insert(2, 56);
        }
    }

    /// 캡처용: 장치 두 대가 연결되어 열려 있는 모습 (작업 스레드 없이 겉모습만). 송신 목록 · 로그도 채운다.
    fn demo_channels(&mut self) {
        let caps = Caps {
            fd: true,
            hw_filter: true,
            modes: true,
            firmware_update: true,
            led: true,
            bus_state: true,
            open_flags: true,
            rx2: true,
            periodic_slots: 8,
            tx_confirm: false,
            // STM32G4 FDCAN 80 MHz 범위 (비트 타이밍 화면)
            timing: Some(baram_can_proto::timing::TimingConst {
                clock: 80_000_000,
                nominal: baram_can_proto::timing::Limits {
                    tseg1_min: 2,
                    tseg1_max: 256,
                    tseg2_min: 2,
                    tseg2_max: 128,
                    sjw_max: 128,
                    brp_min: 1,
                    brp_max: 512,
                    brp_inc: 1,
                },
                data: baram_can_proto::timing::Limits {
                    tseg1_min: 1,
                    tseg1_max: 32,
                    tseg2_min: 1,
                    tseg2_max: 16,
                    sjw_max: 16,
                    brp_min: 1,
                    brp_max: 32,
                    brp_inc: 1,
                },
                tdc_offset: (0, 127),
                tdc_filter: (0, 127),
            }),
        };
        // _CHANNELS: 채널 수 (기본 2, 상태 줄이 넘치는지 볼 때)
        let n = self.shot.as_ref().and_then(|s| s.channels).unwrap_or(2).clamp(1, 32);
        let ports: Vec<String> = (1..=n).map(|i| format!("/dev/cu.usbmodem1{i}01")).collect();
        for (i, port) in ports.iter().map(String::as_str).enumerate() {
            let id = i as ChId + 1;
            let alias = format!("CAN{id}");
            let cfg = ChCfg {
                port: port.into(),
                alias: alias.clone(),
                nominal: Bitrate::K500 as u8,
                data: Bitrate::M2 as u8,
                ..Default::default()
            };
            let target =
                Target { kind: backend::Kind::Fdcan, name: port.into(), desc: "0483:5740 stm32g4-fdcan".into() };
            let (jobs, _) = std::sync::mpsc::channel();
            self.set_name(id, alias);
            self.rec.lock().set_bus(id, Some(cfg.rates_bps()));
            // _BUS: CAN2 의 버스 상태
            let bus = Some(match self.shot.as_ref().and_then(|s| s.bus.as_deref()).filter(|_| id == 2) {
                Some("warning") => BusStatus {
                    state: BusState::Warning,
                    tec: 104,
                    rec: 0,
                    last: Some(backend::ErrKind::Ack),
                    ..Default::default()
                },
                Some("passive") => BusStatus {
                    state: BusState::Passive,
                    tec: 128,
                    rec: 0,
                    last: Some(backend::ErrKind::Ack),
                    ..Default::default()
                },
                Some("busoff") => BusStatus {
                    state: BusState::BusOff,
                    tec: 256,
                    rec: 3,
                    last: Some(backend::ErrKind::Bit0),
                    bus_off: 1,
                    errors: 41,
                },
                _ => BusStatus::default(),
            });
            self.channels.push(Channel {
                id,
                cfg,
                target,
                jobs,
                state: ChState::Online,
                caps,
                version: dev::demo_version().map(Box::new),
                info: None,
                can_open: true,
                hw_filter: None,
                auto: false,
                reopen: false,
                manual_off: false,
                retry_at: None,
                bus,
                fw: None,
                // _LOST=n: CAN2 이 놓친 수
                stat: self.shot.as_ref().and_then(|s| s.lost).filter(|_| id == 2).map(|n| baram_can_proto::rx2::Stat {
                    lost_hw: n / 4,
                    lost_queue: 0,
                    lost_usb: n - n / 4,
                    ..Default::default()
                }),
                // 되읽은 비트 타이밍
                // (CAN1: 데모 설정 500K · 2M 의 펌웨어 표 값)
                timing: (id == 1).then_some(baram_can_proto::timing::Timing {
                    nominal: baram_can_proto::timing::Phase { brp: 10, seg1: 13, seg2: 2, sjw: 2 },
                    data: baram_can_proto::timing::Phase { brp: 2, seg1: 14, seg2: 5, sjw: 5 },
                    tdc: baram_can_proto::timing::Tdc::Manual { offset: 28, filter: 0 },
                }),
            });
        }
        // _BUS 면 상태를 바꾼 CAN2 를 골라 둔다 (Channel 메뉴 · 왼쪽 칸이 그 채널을 보인다)
        self.sel_ch = Some(if self.shot.as_ref().is_some_and(|s| s.bus.is_some()) { 2 } else { 1 });
        let line = |ch: &str, id: &str, data: &str, sel: bool| TxLine {
            selected: sel,
            ch: ch.into(),
            id_hex: id.into(),
            data_hex: data.into(),
            ..Default::default()
        };
        self.s.tx_lines = vec![
            line("CAN1", "7DF", "02 01 0D 00 00 00 00 00", true),
            line("CAN1", "123", "11 22 33 44 00 00 00 00", false),
            line("CAN2", "18DAF110", "02 10 03 00 00 00 00 00", false),
        ];
        self.s.tx_lines[2].ext = true;
        self.s.tx_lines[0].cycle_ms = 100;
        self.s.tx_lines[2].cycle_ms = 1000;
        self.sync_tx_rt();
        self.tx_rt[0].on = true;
        // 캡처: 켠 주기 송신은 장치 슬롯이 보내는 것처럼 (데모 장치는 슬롯 8 개)
        self.tx_rt[0].board = Some(true);
        self.tx_rt[0].count.store(52, Ordering::Relaxed);
        self.tx_rt[1].count.store(3, Ordering::Relaxed);
        for (lvl, m) in [
            (Lvl::Step, "CAN1: connecting /dev/cu.usbmodem1101"),
            (Lvl::Ok, "CAN1: connected /dev/cu.usbmodem1101 (stm32g4-fdcan)"),
            (Lvl::Ok, "CAN1: CAN open: OK"),
            (Lvl::Step, "CAN2: connecting /dev/cu.usbmodem1201"),
            (Lvl::Ok, "CAN2: connected /dev/cu.usbmodem1201 (stm32g4-fdcan)"),
            (Lvl::Ok, "CAN2: CAN open: OK"),
        ] {
            self.logln(lvl, m);
        }
    }

    /// 크기를 바꿀 수 있는 패널: 최소 · 최대. 개발용 캡처 `_PANELS=min|max` 면 그 끝으로 고정해서
    /// 끝까지 끌었을 때의 모습을 본다.
    fn sized(&self, p: egui::Panel, min: f32, max: f32) -> egui::Panel {
        // 최소는 내용이 실제로 필요한 크기라 줄이지 않는다: 줄이면 패널이 내용에 맞춰 다시 커지며
        // 다른 패널을 밀어낸다 (800×500 에서 상태 줄이 창 밖으로 나갔다). 아주 작은 창에서는 대신
        // 가운데 트레이스가 줄어든다 (트레이스는 스크롤되므로 겹치는 것보다 낫다).
        let max = max.max(min);
        let p = p.resizable(true).min_size(min).max_size(max);
        match self.shot.as_ref().and_then(|s| s.panels.as_deref()) {
            Some("min") => p.exact_size(min),
            Some("max") => p.exact_size(max),
            _ => p,
        }
    }

    /// 아래 패널이 다른 패널에 밀려(또는 창이 줄어) 사용자가 정한 높이보다 작으면, 자리가 생기는 대로 그 높이로
    /// 되돌린다 (송신 창을 올렸다 내리면 그래프가 다시 커진다). 지금 끄는 패널은 건드리지 않는다.
    fn restore(&self, p: egui::Panel, name: &'static str, max: f32) -> egui::Panel {
        if self.shot.as_ref().is_some_and(|s| s.panels.is_some()) || self.drag_panel == Some(name) {
            return p;
        }
        match (self.panel_want.get(name), self.panel_h.get(name)) {
            (Some(&want), Some(&now)) if now < want.min(max) - 0.5 => p.exact_size(want.min(max)),
            _ => p,
        }
    }

    /// 그린 아래 패널: 자리(끄는 손잡이 찾기용)와, 사용자가 끄는 중이면 그 높이를 원하는 높이로.
    fn note_panel(&mut self, name: &'static str, rect: egui::Rect) {
        if self.drag_panel == Some(name) || !self.panel_want.contains_key(name) {
            self.panel_want.insert(name, rect.height());
        }
        self.panel_top.insert(name, rect);
    }

    /// 채널 이름표 (화면 · 기록 파일 둘 다).
    fn set_name(&mut self, id: ChId, name: String) {
        self.rec.lock().names.insert(id, name.clone());
        self.names.insert(id, name);
    }

    /// 파일 형식: 확장자로, 없거나 모르면 `default` 로 하고 확장자를 붙인다.
    fn format_for(path: std::path::PathBuf, default: Format) -> (std::path::PathBuf, Format) {
        match path.extension().and_then(|e| e.to_str()).and_then(Format::from_ext) {
            Some(f) => (path, f),
            None => {
                let ext = match default {
                    Format::Csv => "csv",
                    Format::Candump => "log",
                    Format::Asc => "asc",
                };
                (path.with_extension(ext), default)
            }
        }
    }

    fn log_dialog() -> rfd::FileDialog {
        rfd::FileDialog::new()
            .add_filter("candump log", &["log"])
            .add_filter("Vector ASC", &["asc"])
            .add_filter("CSV", &["csv"])
    }

    /// 지금 기록을 파일로 (CSV · candump · ASC). 잠금은 복사하는 동안만.
    fn save_trace(&mut self) {
        let Some(path) = Self::log_dialog().set_file_name("trace.log").save_file() else { return };
        let _ = self.save_trace_to(path);
    }

    /// 기록을 파일로. 형식은 확장자로 (없으면 candump). (경로, 프레임 수)
    fn save_trace_to(&mut self, path: std::path::PathBuf) -> Result<(std::path::PathBuf, usize), String> {
        let (path, fmt) = Self::format_for(path, Format::Candump);
        let rows: Vec<(u64, ChId, Dir, Frame)> =
            self.rec.lock().msgs.iter().map(|e| (e.t_us, e.ch, e.dir, e.frame)).collect();
        let Some(t0) = rows.first().map(|r| r.0) else {
            self.logln(Lvl::Warn, "save trace: nothing to save");
            return Err("nothing to save".into());
        };
        let mut w = LogWriter::new(fmt, t0, self.rec.unix_us(t0));
        let names = &self.names;
        let mut write = || -> std::io::Result<()> {
            let mut f = std::io::BufWriter::new(std::fs::File::create(&path)?);
            f.write_all(w.header().as_bytes())?;
            for (t, ch, dir, frame) in &rows {
                let name = names.get(ch).map_or("?", String::as_str);
                f.write_all(w.line(*t, name, *dir, frame).as_bytes())?;
            }
            f.write_all(w.footer().as_bytes())?;
            f.flush()
        };
        match write() {
            Ok(()) => {
                self.logln(Lvl::Ok, format!("saved {} frames to {}", rows.len(), path.display()));
                Ok((path, rows.len()))
            }
            Err(e) => {
                self.logln(Lvl::Err, format!("save {}: {e}", path.display()));
                Err(e.to_string())
            }
        }
    }

    /// 기록 파일을 열어 트레이스로 본다. 라이브 수신은 일시정지 (다시 시작하면 이어서 쌓인다).
    fn open_log(&mut self) {
        let Some(path) = Self::log_dialog().pick_file() else { return };
        self.open_log_path(&path);
    }

    fn open_log_path(&mut self, path: &std::path::Path) {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                self.logln(Lvl::Err, format!("open {}: {e}", path.display()));
                return;
            }
        };
        let ext = path.extension().and_then(|e| e.to_str()).and_then(Format::from_ext);
        let Some(fmt) = ext.or_else(|| Format::sniff(&text)) else {
            self.logln(Lvl::Err, format!("open {}: unknown format (csv · log · asc)", path.display()));
            return;
        };
        let (rows, skipped) = baram_can_core::logfile::parse(fmt, &text);
        // 파일의 채널 이름마다 번호 (200 부터, 라이브 채널과 겹치지 않게)
        let mut ids: HashMap<String, ChId> = HashMap::new();
        for r in &rows {
            if !ids.contains_key(&r.ch) {
                let id = 200u8.saturating_add(ids.len() as u8);
                ids.insert(r.ch.clone(), id);
            }
        }
        for (name, id) in &ids {
            self.set_name(*id, name.clone());
        }
        let n = rows.len();
        let rp = crate::replay::Replay::new(path.to_path_buf(), rows, &ids, &mut self.rec.lock());
        self.replay = Some(rp);
        self.gv.lock().graph.follow();
        let cap = self.s.trace_rows;
        self.logln(Lvl::Ok, format!("opened {n} frames from {} (replay; live capture paused)", path.display()));
        if n > cap {
            self.logln(Lvl::Warn, format!("the trace keeps {cap} frames before the cursor (Trace > Max rows)"));
        }
        if skipped > 0 {
            self.logln(Lvl::Warn, format!("skipped {skipped} lines (not frames or unreadable)"));
        }
    }

    /// 디스크로 바로 기록 시작 / 멈춤.
    fn toggle_recording(&mut self) {
        let stopped = self.rec.lock().stop_logging();
        if let Some((path, n, err)) = stopped {
            match err {
                None => self.logln(Lvl::Ok, format!("recorded {n} frames to {}", path.display())),
                Some(e) => self.logln(Lvl::Err, format!("recording {}: {e}", path.display())),
            }
            return;
        }
        let Some(path) = Self::log_dialog().set_file_name("record.log").save_file() else { return };
        let _ = self.start_recording(path);
    }

    /// 파일로 바로 기록 시작. 형식은 확장자로 (없으면 candump).
    fn start_recording(&mut self, path: std::path::PathBuf) -> Result<std::path::PathBuf, String> {
        let (path, fmt) = Self::format_for(path, Format::Candump);
        match self.rec.start_logging(&path, fmt) {
            Ok(()) => {
                self.logln(Lvl::Step, format!("recording to {}", path.display()));
                Ok(path)
            }
            Err(e) => {
                self.logln(Lvl::Err, format!("record {}: {e}", path.display()));
                Err(e)
            }
        }
    }

    /// 지금 언어의 화면 문구.
    fn t(&self) -> &'static Tr {
        i18n::tr(&self.s.lang)
    }

    /// 실행하면 창을 모니터 가운데로 (크기는 지난번 그대로). eframe 의 `centered` 는 저장된 창 위치가 덮어써서
    /// 듣지 않으므로, 모니터 크기를 알게 된 첫 화면에서 한 번 옮긴다. 캡처 모드는 그대로 둔다.
    fn center_window_once(&mut self, ctx: &egui::Context) {
        if self.centered || self.shot.is_some() {
            return;
        }
        let (monitor, outer) = ctx.input(|i| (i.viewport().monitor_size, i.viewport().outer_rect));
        let (Some(m), Some(o)) = (monitor, outer) else { return };
        self.centered = true;
        // 모니터보다 크면 왼쪽 위에 붙인다 (제목줄이 화면 밖으로 나가지 않게)
        let pos = egui::pos2(((m.x - o.width()) / 2.0).max(0.0), ((m.y - o.height()) / 2.0).max(0.0));
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
    }

    fn clear_trace(&mut self) {
        if self.replay.is_some() {
            self.close_replay();
            return;
        }
        self.rec.lock().clear();
    }

    /// 리플레이를 닫고 라이브 수신으로 돌아간다 (파일 기록은 비운다).
    fn close_replay(&mut self) {
        if self.replay.take().is_some() {
            let mut r = self.rec.lock();
            r.clear();
            r.paused = false;
            drop(r);
            self.logln(Lvl::Info, "replay closed, live capture resumed");
        }
    }

    fn paused(&self) -> bool {
        self.rec.lock().paused
    }

    /// 화면의 "지금": 리플레이 중이면 커서 시각.
    fn now_us(&self) -> u64 {
        self.replay.as_ref().map_or_else(|| self.rec.now_us(), |r| r.cur_us)
    }

    fn toggle_pause(&mut self) {
        // 리플레이 중에는 Space 가 재생 / 멈춤
        if let Some(rp) = &mut self.replay {
            rp.play(!rp.playing);
            return;
        }
        let p = {
            let mut r = self.rec.lock();
            r.paused = !r.paused;
            r.paused
        };
        self.logln(Lvl::Info, if p { "trace paused" } else { "trace resumed" });
    }

    fn set_hidden(&mut self, h: BTreeSet<(bool, u32)>) {
        self.hidden = h;
        self.hidden_gen += 1;
    }

    fn logln(&mut self, lvl: Lvl, s: impl Into<String>) {
        // 로그는 PC 의 지금 시각 (언제 연결 · 끊김 · 오류가 났는지). 트레이스 Time 은 기록 시작부터의 시간이다.
        let t = chrono::Local::now().format("%H:%M:%S%.3f");
        self.log.push((lvl, format!("[{t}] {}", s.into())));
        if self.log.len() > 2000 {
            self.log.drain(..500);
        }
    }

    // ── 채널 ──────────────────────────────────────────────────

    fn ch(&self, id: ChId) -> Option<&Channel> {
        self.channels.iter().find(|c| c.id == id)
    }

    fn ch_mut(&mut self, id: ChId) -> Option<&mut Channel> {
        self.channels.iter_mut().find(|c| c.id == id)
    }

    fn sel(&self) -> Option<&Channel> {
        self.sel_ch.and_then(|id| self.ch(id))
    }

    fn name(&self, id: ChId) -> String {
        self.names.get(&id).cloned().unwrap_or_else(|| format!("#{id}"))
    }

    fn is_added(&self, port: &str) -> bool {
        self.channels.iter().any(|c| c.cfg.port == port)
    }

    fn alias_used(&self, alias: &str, except: Option<ChId>) -> bool {
        self.channels.iter().any(|c| Some(c.id) != except && c.cfg.alias == alias)
    }

    /// `want` 이 비어 있지 않고 아무도 안 쓰면 그것, 아니면 비어 있는 가장 작은 CANn.
    fn free_alias(&self, want: &str) -> String {
        if !want.is_empty() && !self.alias_used(want, None) {
            return want.into();
        }
        (1..).map(|n| format!("CAN{n}")).find(|a| !self.alias_used(a, None)).unwrap_or_default()
    }

    fn scan(&mut self) {
        self.targets = backend::scan(self.s.show_all_ports);
        self.sel_target = self
            .targets
            .iter()
            .position(|t| t.name == self.s.last_port && !self.is_added(&t.name))
            .or_else(|| self.targets.iter().position(|t| !self.is_added(&t.name)))
            .unwrap_or(0);
        let n = self.targets.len();
        self.logln(Lvl::Info, format!("scan: {n} device(s)"));
    }

    fn target_addable(&self) -> bool {
        self.targets.get(self.sel_target).is_some_and(|t| !self.is_added(&t.name))
    }

    fn add_selected(&mut self) {
        if let Some(t) = self.targets.get(self.sel_target).cloned() {
            self.add_channel(t);
        }
    }

    fn add_channel(&mut self, t: Target) {
        if self.is_added(&t.name) {
            self.logln(Lvl::Warn, format!("{} is already added", t.name));
            return;
        }
        let saved = self.s.channels.iter().find(|c| c.port == t.name).cloned();
        let want = saved.as_ref().map(|c| c.alias.clone()).unwrap_or_default();
        let mut cfg = saved.unwrap_or_default();
        cfg.port = t.name.clone();
        cfg.alias = self.free_alias(&want);

        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let jobs = backend::spawn_worker(&self.bus, id);
        let _ = jobs.send(Job::Connect(t.clone()));
        self.logln(Lvl::Step, format!("{}: connecting {}", cfg.alias, t.name));
        self.set_name(id, cfg.alias.clone());
        self.s.last_port = t.name.clone();
        self.channels.push(Channel {
            id,
            cfg,
            target: t,
            jobs,
            state: ChState::Connecting,
            caps: Caps::default(),
            version: None,
            info: None,
            can_open: false,
            hw_filter: None,
            auto: false,
            reopen: false,
            manual_off: false,
            retry_at: None,
            bus: None,
            fw: None,
            stat: None,
            timing: None,
        });
        self.sel_ch = Some(id);
    }

    /// 채널을 지운다. 작업 스레드는 `Job` 보내는 쪽이 사라지면 장치를 닫고 끝난다.
    fn remove_channel(&mut self, id: ChId) {
        let Some(i) = self.channels.iter().position(|c| c.id == id) else { return };
        let c = self.channels.remove(i);
        self.s.remember(&c.cfg);
        self.logln(Lvl::Info, format!("{}: removed", c.cfg.alias));
        if self.sel_ch == Some(id) {
            self.sel_ch = self.channels.first().map(|c| c.id);
        }
    }

    /// 뽑혀서 끊긴 채널은 1 초마다 조용히 다시 붙어 본다 (작업 스레드에서, 화면을 막지 않는다).
    /// 포트가 아직 없으면 바로 실패하고, 생기면 붙는다 (`Event::Connected` 에서 버스도 다시 연다).
    fn auto_reconnect(&mut self, ctx: &egui::Context) {
        let now = std::time::Instant::now();
        let mut waiting = false;
        for c in self.channels.iter_mut().filter(|c| c.auto && c.state == ChState::Offline) {
            waiting = true;
            if c.retry_at.is_none_or(|t| t <= now) {
                c.retry_at = Some(now + RETRY);
                c.job(Job::Reconnect(c.target.clone()));
            }
        }
        if waiting {
            ctx.request_repaint_after(RETRY);
        }
    }

    fn reconnect(&mut self, id: ChId) {
        if let Some(c) = self.ch_mut(id) {
            c.state = ChState::Connecting;
            c.job(Job::Connect(c.target.clone()));
            let msg = format!("{}: connecting {}", c.cfg.alias, c.target.name);
            self.logln(Lvl::Step, msg);
        }
    }

    /// 이름 바꾸기. 비었거나 겹치면 되돌린다. 송신 목록에서 옛 이름을 가리키던 줄도 따라 바꾼다.
    fn rename(&mut self, id: ChId, new: String) {
        let new = new.trim().to_string();
        let Some(old) = self.ch(id).map(|c| c.cfg.alias.clone()) else { return };
        if new == old {
            return;
        }
        if new.is_empty() || self.alias_used(&new, Some(id)) {
            self.logln(Lvl::Err, format!("{old}: name '{new}' is empty or in use"));
            self.alias_edit.1 = old;
            return;
        }
        for l in self.s.tx_lines.iter_mut().filter(|l| l.ch == old) {
            l.ch = new.clone();
        }
        if let Some(c) = self.ch_mut(id) {
            c.cfg.alias = new.clone();
        }
        self.set_name(id, new.clone());
        self.logln(Lvl::Info, format!("{old}: renamed to {new}"));
    }

    fn drain_events(&mut self) {
        while let Ok((id, ev)) = self.events.try_recv() {
            let name = self.name(id);
            match ev {
                Event::Log(lvl, s) => self.logln(lvl, format!("{name}: {s}")),
                Event::DeviceLog(s) => self.logln(Lvl::Info, format!("{name}: dev: {}", s.trim_end())),
                Event::Connected { target, caps, version, info } => {
                    let again = self.ch(id).is_some_and(|c| c.auto);
                    let what = if again { "reconnected" } else { "connected" };
                    self.logln(Lvl::Ok, format!("{name}: {what} {} ({})", target.name, target.kind.label()));
                    let mut reopen = false;
                    if let Some(c) = self.ch_mut(id) {
                        c.state = ChState::Online;
                        c.caps = caps;
                        c.version = version;
                        c.info = info;
                        c.target = target;
                        c.auto = false;
                        c.manual_off = false;
                        c.retry_at = None;
                        // 뽑히기 전에 열려 있었으면 같은 설정(필터 포함)으로 다시 연다
                        reopen = std::mem::take(&mut c.reopen);
                    }
                    if reopen {
                        self.open_now(id);
                    }
                    // 펌웨어를 바꿔 끼우고 다시 붙었으면 판을 확인한다
                    self.fw_reconnected(id);
                    // 개발용 캡처(_VIRTUAL): 연결되면 바로 연다
                    if self.shot.as_ref().is_some_and(|s| s.virt) {
                        self.open_now(id);
                    }
                }
                Event::Disconnected => {
                    self.rec.lock().set_bus(id, None);
                    let was = self.ch(id).map(|c| c.state);
                    let mut waiting = false;
                    if let Some(c) = self.ch_mut(id) {
                        // 연결된 채로 끊겼고 사용자가 끊은 게 아니면(뽑힘) 다시 생길 때 자동으로 붙는다
                        if was == Some(ChState::Online) && !c.manual_off {
                            c.auto = true;
                            c.reopen = c.can_open;
                        }
                        if c.auto {
                            c.retry_at = Some(std::time::Instant::now() + RETRY);
                            waiting = true;
                        }
                        c.state = ChState::Offline;
                        c.can_open = false;
                        c.version = None;
                        c.info = None;
                        c.hw_filter = None;
                        c.bus = None;
                        c.stat = None;
                    }
                    if was == Some(ChState::Online) {
                        let more = if waiting { " (reconnects when the device is back)" } else { "" };
                        self.logln(Lvl::Warn, format!("{name}: disconnected{more}"));
                    }
                }
                Event::CanOpened(o) => {
                    let rates = self.ch(id).map(|c| c.cfg.rates_bps());
                    if let Some(c) = self.ch_mut(id) {
                        c.can_open = o;
                        if !o {
                            c.bus = None;
                            c.timing = None;
                        }
                        // 장치의 수는 열 때 0 부터
                        c.stat = None;
                    }
                    self.rec.lock().set_bus(id, if o { rates } else { None });
                }
                Event::Timing(t) => {
                    if let Some(c) = self.ch_mut(id) {
                        c.timing = Some(t);
                    }
                }
                Event::PeriodicStopped(key) => {
                    if let Some(rt) = self.tx_rt.iter_mut().find(|r| r.key == key) {
                        rt.on = false;
                        rt.sent = None;
                        rt.board = None;
                    }
                }
                Event::PeriodicBy { key, board } => {
                    if let Some(rt) = self.tx_rt.iter_mut().find(|r| r.key == key) {
                        rt.board = Some(board);
                    }
                }
                // 놓친 것이 늘면 로그에 (몇 개 · 어디서)
                Event::Stat(st) => {
                    let before = self.ch(id).and_then(|c| c.stat).map_or(0, |p| p.lost());
                    if let Some(c) = self.ch_mut(id) {
                        c.stat = Some(st);
                    }
                    if st.lost() > before {
                        self.logln(
                            Lvl::Warn,
                            format!(
                                "{name}: lost {} frame(s) (controller {}, board queue {}, USB {})",
                                st.lost() - before,
                                st.lost_hw,
                                st.lost_queue,
                                st.lost_usb
                            ),
                        );
                    }
                }
                Event::FwProgress { step, done, total } => self.fw_progress(id, step, done, total),
                Event::FwDone(r) => self.fw_sent(id, r),
                // 상태가 바뀔 때만 로그에 (카운터만 바뀐 것은 가리키면 보인다). 처음 열려 Active 인 것은 조용히.
                Event::BusStatus(b) => {
                    let before = self.ch(id).and_then(|c| c.bus).map(|p| p.state);
                    if let Some(c) = self.ch_mut(id) {
                        c.bus = Some(b);
                    }
                    if before.is_some_and(|p| p != b.state) {
                        let lvl = match b.state {
                            BusState::Active => Lvl::Ok,
                            BusState::Warning | BusState::Passive => Lvl::Warn,
                            BusState::BusOff => Lvl::Err,
                        };
                        let last = b.last.map_or("none", |k| k.label());
                        self.logln(
                            lvl,
                            format!(
                                "{name}: bus {} (TEC {}, REC {}, last error {last})",
                                b.state.label(),
                                b.tec,
                                b.rec
                            ),
                        );
                    }
                }
                // 보드에 걸린 필터. 화면의 칸(사용자가 고친 값)은 건드리지 않는다 — 다르면 "적용 안 됨"
                Event::CanFilter(f) => {
                    if let Some(c) = self.ch_mut(id) {
                        c.hw_filter = Some(f);
                    }
                }
            }
        }
    }

    fn any_open(&self) -> bool {
        self.channels.iter().any(|c| c.can_open)
    }

    /// 송신 줄 하나가 보낼 채널 · 프레임. 안 되면 로그에 찍을 까닭.
    fn tx_target(&self, i: usize) -> Result<(ChId, Frame), String> {
        let l = &self.s.tx_lines[i];
        let n = i + 1;
        let c =
            self.channels.iter().find(|c| c.cfg.alias == l.ch).ok_or(format!("tx line {n}: no channel '{}'", l.ch))?;
        if !c.can_open {
            return Err(format!("tx line {n}: {} is not open", l.ch));
        }
        let f = l.to_frame().map_err(|e| format!("tx line {n}: {e:?}"))?;
        Ok((c.id, f))
    }

    /// 줄 하나를 한 번 보낸다. 기록(TX)은 작업 스레드가 실제로 보낸 순간에 넣는다.
    fn send_line(&mut self, i: usize) {
        self.sync_tx_rt();
        match self.tx_target(i) {
            Ok((id, f)) => {
                let count = self.tx_rt[i].count.clone();
                if let Some(c) = self.ch(id) {
                    c.job(Job::CanSend(f, Some(count)));
                }
            }
            Err(e) => self.logln(Lvl::Err, e),
        }
    }

    /// 고른(Sel) 줄을 한 번씩 보낸다.
    fn send_selected(&mut self) {
        for i in 0..self.s.tx_lines.len() {
            if self.s.tx_lines[i].selected {
                self.send_line(i);
            }
        }
    }

    /// `tx_rt` 길이를 송신 목록에 맞춘다 (줄을 더하거나 불러왔을 때).
    fn sync_tx_rt(&mut self) {
        while self.tx_rt.len() < self.s.tx_lines.len() {
            let key = self.next_tx_key;
            self.next_tx_key += 1;
            self.tx_rt.push(TxRt::new(key));
        }
        self.tx_rt.truncate(self.s.tx_lines.len());
    }

    /// 켜진 주기 송신 줄을 작업 스레드에 맞춘다: 새로 켰거나, 데이터 · 주기 · 채널을 바꿨거나, 껐으면 알린다.
    /// 매 프레임 부른다. 편집 중이라 데이터가 틀린 동안은 하던 것을 그대로 둔다.
    fn sync_periodic(&mut self) {
        self.sync_tx_rt();
        for i in 0..self.s.tx_lines.len() {
            let (on, sent) = (self.tx_rt[i].on, self.tx_rt[i].sent);
            let l = &self.s.tx_lines[i];
            let want = if on && l.cycle_ms > 0 {
                match self.tx_target(i) {
                    Ok((id, f)) => Some((id, f, l.cycle_ms)),
                    // 채널은 열려 있고 데이터만 틀림(입력 중) → 그대로
                    Err(_)
                        if l.to_frame().is_err() && self.channels.iter().any(|c| c.cfg.alias == l.ch && c.can_open) =>
                    {
                        sent
                    }
                    Err(_) => None,
                }
            } else {
                None
            };
            if want == sent {
                continue;
            }
            let key = self.tx_rt[i].key;
            if let Some((old, ..)) = sent {
                if want.is_none_or(|(id, ..)| id != old) {
                    if let Some(c) = self.ch(old) {
                        c.job(Job::StopPeriodic(key));
                    }
                }
            }
            if let Some((id, frame, ms)) = want {
                let count = self.tx_rt[i].count.clone();
                let period = Duration::from_millis(ms as u64);
                if let Some(c) = self.ch(id) {
                    c.job(Job::Periodic { key, frame, period, count });
                }
            }
            let rt = &mut self.tx_rt[i];
            rt.sent = want;
            if want.is_none() {
                rt.on = false;
            }
        }
    }

    fn stop_all_periodic(&mut self) {
        for rt in &mut self.tx_rt {
            rt.on = false;
        }
        self.sync_periodic();
    }

    fn remove_tx_line(&mut self, i: usize) {
        self.sync_tx_rt();
        self.tx_rt[i].on = false;
        self.sync_periodic();
        self.s.tx_lines.remove(i);
        self.tx_rt.remove(i);
        self.tx_cur = match self.tx_cur {
            Some(c) if c == i => None,
            Some(c) if c > i => Some(c - 1),
            c => c,
        };
    }

    /// 송신 목록을 CSV 로 저장 (원본 fdcan-gui 의 can_send.csv 와 같은 앞 7 열 + Ch, Cycle).
    fn save_tx_list(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name("can_send.csv").save_file()
        else {
            return;
        };
        let text = baram_can_core::txlist::to_csv(&self.s.tx_lines);
        match std::fs::write(&path, text) {
            Ok(()) => self.logln(Lvl::Ok, format!("saved {} lines to {}", self.s.tx_lines.len(), path.display())),
            Err(e) => self.logln(Lvl::Err, format!("save {}: {e}", path.display())),
        }
    }

    fn load_tx_list(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).pick_file() else { return };
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                self.logln(Lvl::Err, format!("load {}: {e}", path.display()));
                return;
            }
        };
        let (lines, bad) = baram_can_core::txlist::from_csv(&text);
        self.stop_all_periodic();
        self.tx_rt.clear();
        let n = lines.len();
        self.s.tx_lines = lines;
        self.sync_tx_rt();
        self.logln(Lvl::Ok, format!("loaded {n} lines from {}", path.display()));
        if !bad.is_empty() {
            self.logln(Lvl::Warn, format!("skipped bad lines: {bad:?}"));
        }
    }

    /// 기록의 프레임 하나를 송신 목록 끝에 더한다 (Trace 줄의 오른쪽 클릭).
    fn add_tx_from(&mut self, ch: String, f: Frame) {
        use baram_can_proto::can::FrameFormat;
        self.s.tx_lines.push(TxLine {
            selected: false,
            ch,
            id_hex: fmt::id(&f),
            ext: f.id_type == IdType::Ext,
            fd: f.format != FrameFormat::Classic,
            brs: f.format == FrameFormat::FdBrs,
            dlc: f.dlc,
            data_hex: fmt::data_hex(&f),
            cycle_ms: 0,
        });
        self.sync_tx_rt();
    }

    // ── 화면 조각 ─────────────────────────────────────────────

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        let config = egui::containers::menu::MenuConfig::new().style(theme::menu_style);
        let want = self.shot.as_ref().and_then(|s| s.menu.clone());
        let force = |name: &str| want.as_deref().is_some_and(|w| w.eq_ignore_ascii_case(name));
        egui::MenuBar::new().style(theme::menu_bar_style).config(config).ui(ui, |ui| {
            // 두 번째 인자: 그 메뉴에 체크 · 라디오 항목이 있으면 true (모든 줄 앞에 표시 칸).
            theme::menu_top(ui, t.m_file, false, force("File"), |ui, m| {
                if ui.button(m.item(t.open_log)).clicked() {
                    self.open_log();
                }
                if ui.add_enabled(self.replay.is_some(), egui::Button::new(m.item(t.close_replay))).clicked() {
                    self.close_replay();
                }
                if ui.button(m.item(t.save_trace)).clicked() {
                    self.save_trace();
                }
                theme::menu_sep(ui);
                let recording = self.rec.lock().logger.is_some();
                if ui.button(m.item(if recording { t.stop_record } else { t.record_file })).clicked() {
                    self.toggle_recording();
                }
                theme::menu_sep(ui);
                if ui.button(m.item(t.clear_log)).clicked() {
                    self.log.clear();
                }
                theme::menu_sep(ui);
                if ui.button(m.item(t.quit)).clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            theme::menu_top(ui, t.m_channel, false, force("Channel"), |ui, m| {
                let scan = egui::Button::new(m.item(t.scan_devices)).shortcut_text(ui.ctx().format_shortcut(&KEY_SCAN));
                if ui.add(scan).clicked() {
                    self.scan();
                }
                // 장치 목록을 어떻게 거를지. 바꾸면 바로 다시 읽는다.
                let all = self.s.show_all_ports;
                m.sub(ui, t.device_list, true, |ui, m| {
                    m.radio(ui, &mut self.s.show_all_ports, false, t.supported_only)
                        .on_hover_text(t.supported_only_tip);
                    m.radio(ui, &mut self.s.show_all_ports, true, t.all_ports).on_hover_text(t.all_ports_tip);
                });
                if self.s.show_all_ports != all {
                    self.scan();
                }
                if ui.add_enabled(self.target_addable(), egui::Button::new(m.item(t.add_selected))).clicked() {
                    self.add_selected();
                }
                theme::menu_sep(ui);
                let id = self.sel_ch;
                self.channel_actions(ui, Some(m), id);
                theme::menu_sep(ui);
                let send =
                    egui::Button::new(m.item(t.send_selected)).shortcut_text(ui.ctx().format_shortcut(&KEY_SEND));
                if ui.add_enabled(self.any_open(), send).clicked() {
                    self.send_selected();
                }
            });
            theme::menu_top(ui, t.m_trace, true, force("Trace"), |ui, m| {
                let label = match &self.replay {
                    Some(r) if r.playing => t.pause,
                    Some(_) => t.play,
                    None if self.paused() => t.resume,
                    None => t.pause,
                };
                let pause = egui::Button::new(m.item(label)).shortcut_text(ui.ctx().format_shortcut(&KEY_PAUSE));
                if ui.add(pause).clicked() {
                    self.toggle_pause();
                }
                if ui.button(m.item(t.clear)).clicked() {
                    self.clear_trace();
                }
                // 창을 여는 항목 (켜고 끄는 항목들과 섞지 않는다)
                if ui.button(m.item(t.cap_menu)).clicked() {
                    self.open_capture_win();
                }
                theme::menu_sep(ui);
                m.radio(ui, &mut self.s.by_id, false, t.by_time);
                m.radio(ui, &mut self.s.by_id, true, t.by_id);
                theme::menu_sep(ui);
                m.check(ui, &mut self.s.auto_scroll, t.auto_scroll);
                m.check(ui, &mut self.s.show_hw_ts, t.hw_ts_column);
                m.check(ui, &mut self.s.show_marks, t.marks_rows).on_hover_text(t.marks_rows_tip);
                m.check(ui, &mut self.s.show_seq, t.seq_column).on_hover_text(t.seq_column_tip);
                let before = self.s.trace_rows;
                m.sub(ui, t.max_rows, true, |ui, m| {
                    for (n, label) in TRACE_ROWS {
                        m.radio(ui, &mut self.s.trace_rows, n, label);
                    }
                });
                if self.s.trace_rows != before {
                    self.rec.lock().msgs.set_capacity(self.s.trace_rows);
                }
            });
            theme::menu_top(ui, t.m_signals, true, force("Signals"), |ui, m| {
                if ui.button(m.item(t.load_dbc)).clicked() {
                    self.load_dbc();
                }
                if ui.button(m.item(t.load_example)).clicked() {
                    self.merge_dbc(signals::EXAMPLE_DBC, "example");
                }
                let has = !self.s.signals.is_empty();
                if ui.add_enabled(has, egui::Button::new(m.item(t.save_dbc))).clicked() {
                    self.save_dbc();
                }
                if ui.add_enabled(has, egui::Button::new(m.item(t.clear_signals))).clicked() {
                    self.s.signals = Default::default();
                }
                theme::menu_sep(ui);
                // 편집기는 켜고 끄는 항목이 아니라 여는 동작 (닫기는 창 오른쪽 위 × · Esc)
                if ui.button(m.item(&format!("{}...", t.signal_editor))).clicked() {
                    self.editor.open = true;
                }
                theme::menu_sep(ui);
                if ui.add_enabled(has, egui::Button::new(m.item(t.save_values))).clicked() {
                    self.save_signal_values();
                }
            });
            theme::menu_top(ui, t.m_view, true, force("View"), |ui, m| {
                for p in theme::ALL {
                    m.radio(ui, &mut self.s.theme, p.name.to_string(), t.theme_label(p.name));
                }
                m.sub(ui, t.font_size, true, |ui, m| {
                    for px in theme::FONT_SIZES {
                        m.radio(ui, &mut self.s.font_px, px, &format!("{px} px"));
                    }
                });
                theme::menu_sep(ui);
                // 패널은 모두 여기서 켜고 끈다 (끄기는 각 패널 제목 오른쪽 끝 × 로도)
                m.check(ui, &mut self.show_ids, t.id_list);
                m.check(ui, &mut self.s.show_signals, t.signal_panel);
                m.check(ui, &mut self.s.show_graph, t.graph);
                m.check(ui, &mut self.s.show_tx, t.tx_panel);
                m.check(ui, &mut self.s.show_log, t.log_panel);
                theme::menu_sep(ui);
                m.check(ui, &mut self.s.control, t.ext_control).on_hover_text(t.ext_control_tip);
                // 언어 이름은 그 언어로 쓴다 (지금 언어를 못 읽어도 찾을 수 있게).
                m.sub(ui, t.language, true, |ui, m| {
                    for (code, label) in i18n::LANGS {
                        m.radio(ui, &mut self.s.lang, code.to_string(), label);
                    }
                });
            });
            theme::menu_top(ui, t.m_help, false, force("Help"), |ui, m| {
                if ui.button(m.item(t.about)).clicked() {
                    self.show_about = true;
                }
            });
        });
    }

    /// 메뉴 안이면 `menu` 의 규칙(표시 칸)을 따른다.
    /// 채널 하나의 동작 (Channel 메뉴는 고른 채널, 채널 줄의 ⋯ 메뉴는 그 줄).
    fn channel_actions(&mut self, ui: &mut egui::Ui, menu: Option<theme::Menu>, id: Option<ChId>) {
        let t = self.t();
        let l = |s: &str| menu.map_or_else(|| s.to_string(), |m| m.item(s));
        let Some((id, state, led)) = id.and_then(|id| self.ch(id)).map(|c| (c.id, c.state, c.caps.led)) else {
            ui.add_enabled(false, egui::Button::new(l(t.remove)));
            return;
        };
        let online = state == ChState::Online;
        // Bus-off 면 맨 위에 다시 열기 (닫고 같은 설정으로 연다)
        if self.ch(id).is_some_and(|c| c.bus_off())
            && ui.button(l(t.reopen_bus)).on_hover_text(t.reopen_bus_tip).clicked()
        {
            self.reopen_bus(id);
        }
        // 메뉴에서도 버스를 열고 닫는다 (왼쪽 패널의 Bus 칸이 스크롤 아래에 있어 안 보일 때가 있다)
        if menu.is_some() {
            let opened = self.ch(id).is_some_and(|c| c.can_open);
            let label = if opened { t.close_bus } else { t.open_bus };
            if ui.add_enabled(online, egui::Button::new(l(label))).clicked() {
                self.toggle_bus(id);
            }
        }
        if state == ChState::Offline {
            if ui.button(l(t.reconnect)).clicked() {
                self.reconnect(id);
            }
        } else if ui.add_enabled(online, egui::Button::new(l(t.disconnect))).clicked() {
            if let Some(c) = self.ch_mut(id) {
                // 일부러 끊었으니 자동으로 다시 붙지 않는다
                c.manual_off = true;
                c.auto = false;
                c.job(Job::Disconnect);
            }
        }
        // LED 는 장치가 지원할 때만 (Caps::led)
        if online && led && ui.button(l(t.blink_led)).clicked() {
            if let Some(c) = self.ch(id) {
                c.job(Job::Led);
            }
        }
        // 펌웨어 업데이트는 장치가 지원할 때만 (Caps::firmware_update)
        if online && self.ch(id).is_some_and(|c| c.caps.firmware_update) && ui.button(l(t.fw_menu)).clicked() {
            self.open_fw(id);
        }
        // 지우기는 되돌릴 수 없으니 떼어 둔다
        theme::menu_sep(ui);
        if ui.button(l(t.remove)).clicked() {
            self.remove_channel(id);
        }
    }

    /// 버스 열기 ↔ 닫기.
    fn toggle_bus(&mut self, id: ChId) {
        match self.ch(id).filter(|c| !c.fw.as_ref().is_some_and(|r| r.busy())) {
            Some(c) if c.can_open => c.job(Job::CanClose),
            Some(_) => {
                self.open_now(id);
            }
            None => {}
        }
    }

    /// 버스를 연다 (설정 그대로). 비트 타이밍을 못 만들면 열지 않고 로그에 남긴다.
    pub(crate) fn open_now(&mut self, id: ChId) -> bool {
        let Some(c) = self.ch(id) else { return false };
        match c.open_job() {
            Ok(j) => {
                c.job(j);
                true
            }
            Err(e) => {
                let name = self.name(id);
                self.logln(Lvl::Err, format!("{name}: cannot open: {e}"));
                false
            }
        }
    }

    /// Bus-off 에서 돌아오기: 닫고 같은 설정(필터 포함)으로 다시 연다.
    fn reopen_bus(&mut self, id: ChId) {
        if let Some(c) = self.ch(id) {
            c.job(Job::CanClose);
        }
        self.open_now(id);
        let name = self.name(id);
        self.logln(Lvl::Info, format!("{name}: reopen bus"));
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        ui.horizontal(|ui| {
            theme::field(ui, t.device);
            let used: Vec<bool> = self.targets.iter().map(|t| self.is_added(&t.name)).collect();
            // 붙였는지는 목록의 Remove 단추 · 옆의 수가 알려 주므로 이름에 "(added)" 를 붙이지 않는다
            let text = |t: &Target| format!("{} [{}]", t.name, t.kind.label());
            let label = self.targets.get(self.sel_target).map(text).unwrap_or_else(|| t.no_device.into());
            // 폭: 가장 긴 이름 + 단추가 들어가게 (붙이고 떼도 바뀌지 않는다). 창이 좁으면 이름을 … 로 줄인다
            let font = egui::TextStyle::Button.resolve(ui.style());
            let name_w = |s: String| ui.fonts_mut(|f| f.layout_no_wrap(s, font.clone(), egui::Color32::WHITE).size().x);
            let longest = self.targets.iter().map(|tg| name_w(text(tg))).fold(0.0, f32::max);
            // 붙인 장치의 채널 이름(CAN1)을 단추 왼쪽 같은 열에. 버스 상태는 아래 채널 목록 · 상태 줄에 있으니 여기엔 없다.
            // 열 폭은 가장 긴 채널 이름 (최소 CANn 자리) — 줄마다 같은 자리, 처음 붙여도 폭이 거의 안 바뀜
            let badges: Vec<Option<String>> = self
                .targets
                .iter()
                .map(|tg| self.channels.iter().find(|c| c.cfg.port == tg.name).map(|c| c.cfg.alias.clone()))
                .collect();
            let alias_n = self.channels.iter().map(|c| c.cfg.alias.chars().count()).max().unwrap_or(0).max(4);
            let badge_w = name_w("W".repeat(alias_n));
            let btn_w = name_w(t.add.to_string()).max(name_w(t.remove.to_string()));
            let sp = ui.spacing();
            let need = longest
                + badge_w
                + btn_w
                + sp.button_padding.x * 4.0
                + sp.item_spacing.x * 2.0
                + sp.menu_margin.sum().x
                + 16.0;
            let combo_w = need.max(360.0).min((ui.available_width() - 160.0).max(240.0));
            // 줄마다 오른쪽 끝에 Add (아직 채널이 아니면) · Remove (붙였으면): 고르고 Add 를 따로 누르지 않게.
            // 단추를 눌러도 목록은 열려 있다 (여럿을 이어서 붙이게). 이름을 누르면 고르고 닫힌다.
            let mut act: Option<(usize, bool)> = None;
            let force_open =
                self.shot.as_ref().and_then(|s| s.menu.as_deref()).is_some_and(|m| m.eq_ignore_ascii_case("device"));
            let combo = egui::ComboBox::from_id_salt("dev")
                .width(combo_w)
                .selected_text(label)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show_ui(ui, |ui| {
                    let row_h = ui.spacing().interact_size.y + 4.0;
                    for (i, tg) in self.targets.iter().enumerate() {
                        let w = ui.available_width();
                        let lay = egui::Layout::right_to_left(egui::Align::Center);
                        ui.allocate_ui_with_layout(egui::vec2(w, row_h), lay, |ui| {
                            // 줄 바탕(가리킴 · 고름)은 단추까지 줄 전체에. 단추보다 먼저 그려지게 자리만 잡아 두고 끝에 채운다
                            let row = egui::Rect::from_min_size(ui.max_rect().min, egui::vec2(w, row_h));
                            let bg_slot = ui.painter().add(egui::Shape::Noop);
                            // Remove 는 가리키면 빨간 글자 (지우는 동작)
                            let clicked = if used[i] {
                                theme::remove_button(ui, i, t.remove, &[t.add, t.remove]).clicked()
                            } else {
                                theme::fixed_button(ui, t.add, &[t.add, t.remove]).clicked()
                            };
                            if clicked {
                                act = Some((i, used[i]));
                            }
                            // 채널 열 (붙인 장치만 글자, 아니면 빈 자리)
                            let (brect, rb) = ui.allocate_exact_size(egui::vec2(badge_w, row_h), egui::Sense::click());
                            if let Some(alias) = &badges[i] {
                                let font = egui::TextStyle::Button.resolve(ui.style());
                                let col = theme::tone(ui, Tone::Normal);
                                ui.painter().text(
                                    egui::pos2(brect.left(), brect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    alias,
                                    font,
                                    col,
                                );
                            }
                            // 남은 자리 전체가 이름 칸 (가리키면 칠하고, 누르면 고르고 닫는다)
                            let (rect, r) =
                                ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::click());
                            let r = r.on_hover_text(format!("{} [{}]\n{}", tg.name, tg.kind.label(), tg.desc));
                            let v = ui.visuals();
                            let hovered = ui.rect_contains_pointer(row);
                            let sel = self.sel_target == i;
                            if hovered || sel {
                                let bg = if hovered { v.widgets.hovered.weak_bg_fill } else { v.selection.bg_fill };
                                ui.painter().set(bg_slot, egui::epaint::RectShape::filled(row, 2.0, bg));
                            }
                            // 붙였는지는 채널 열 · Remove 단추가 알려 주므로 이름은 같은 색, 긴 포트 이름은 … 로 줄인다
                            let tone = Tone::Head;
                            let font = egui::TextStyle::Button.resolve(ui.style());
                            let pad = ui.spacing().button_padding.x;
                            let mut job =
                                egui::text::LayoutJob::simple_singleline(text(tg), font, theme::tone(ui, tone));
                            job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - pad * 2.0);
                            let g = ui.painter().layout_job(job);
                            let pos = egui::pos2(rect.left() + pad, rect.center().y - g.size().y / 2.0);
                            ui.painter().galley(pos, g, theme::tone(ui, tone));
                            // 누르면 고른다. 붙인 장치면 왼쪽 채널 목록에서도 그 채널을 고른다 (설정이 바로 보이게)
                            if r.clicked() || rb.clicked() {
                                self.sel_target = i;
                                if let Some(c) = self.channels.iter().find(|c| c.cfg.port == tg.name) {
                                    self.sel_ch = Some(c.id);
                                }
                                ui.close();
                            }
                        });
                    }
                });
            // 개발용 캡처: `_MENU=Device` 면 목록을 펼친다
            if force_open && combo.inner.is_none() {
                egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&combo.response));
                ui.ctx().request_repaint();
            }
            if let Some((i, added)) = act {
                if added {
                    let port = self.targets[i].name.clone();
                    if let Some(id) = self.channels.iter().find(|c| c.cfg.port == port).map(|c| c.id) {
                        self.remove_channel(id);
                    }
                } else {
                    self.sel_target = i;
                    self.add_channel(self.targets[i].clone());
                }
            }
            // 붙인 수 / 찾은 수 (예: 1/3). 더 붙일 수 있으면 Info, 모두 붙였거나 없으면 흐리게
            let free = used.iter().filter(|u| !**u).count();
            let tone = if free > 0 { Tone::Info } else { Tone::Dim };
            let n = format!("{}/{}", used.len() - free, used.len());
            ui.label(theme::text(ui, n, tone)).on_hover_text((t.devices_tip)(free, used.len()));
            if ui.button(t.scan).clicked() {
                self.scan();
            }
        });
    }

    fn left_panel(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        theme::section(ui, t.s_channels);
        if self.channels.is_empty() {
            theme::inset(ui, |ui| ui.weak(t.no_channel_hint));
        }
        // 줄마다: ● 이름 상태 포트 … [Open/Close] [⋯]. 자주 쓰는 버스 열기 · 닫기는 줄에 바로,
        // 나머지(연결 끊기 · LED · 지우기)는 ⋯ 메뉴(줄 오른쪽 클릭도 같다)에.
        let rows: Vec<_> = self
            .channels
            .iter()
            .map(|c| {
                let (on, st, tone) = c.status();
                // 좁으면 포트가 … 로 줄어든다 (전체는 마우스를 올려서)
                let text = format!("{:<6} {:<7} {}", c.cfg.alias, st, c.cfg.port_short());
                let mut tip = format!("{st} · {}", c.target.desc);
                if let Some(b) = c.bus_tip(t) {
                    tip = format!("{tip}\n{b}");
                }
                (c.id, on, tone, text, tip, c.can_open, c.state == ChState::Online)
            })
            .collect();
        for (id, on, tone, text, desc, opened, online) in rows {
            ui.horizontal(|ui| {
                theme::dot(ui, on, tone);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // 메뉴 막대의 메뉴와 같은 여백 · 모양 (egui 기본 팝업 메뉴는 글자 좌우 여백이 거의 없다)
                    let config = egui::containers::menu::MenuConfig::new().style(theme::menu_style);
                    egui::containers::menu::MenuButton::new("⋯")
                        .config(config)
                        .ui(ui, |ui| self.channel_actions(ui, Some(theme::Menu { gutter: false }), Some(id)));
                    let label = if opened { t.close } else { t.open };
                    let tip = if opened { t.close_bus } else { t.open_bus };
                    ui.add_enabled_ui(online, |ui| {
                        if theme::fixed_button(ui, label, &[t.open, t.close]).on_hover_text(tip).clicked() {
                            self.toggle_bus(id);
                        }
                    });
                    ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                        // 좁으면 두 줄로 접히지 않고 … 로 줄인다 (전체는 마우스를 올려서)
                        let b = egui::Button::selectable(self.sel_ch == Some(id), text).truncate();
                        let r = ui.add(b).on_hover_text(desc);
                        if r.clicked() {
                            self.sel_ch = Some(id);
                        }
                        r.context_menu(|ui| {
                            theme::menu_style(ui.style_mut());
                            self.channel_actions(ui, Some(theme::Menu { gutter: false }), Some(id));
                        });
                    });
                });
            });
        }

        let Some(id) = self.sel_ch.filter(|id| self.ch(*id).is_some()) else { return };
        if self.alias_edit.0 != id {
            self.alias_edit = (id, self.ch(id).map(|c| c.cfg.alias.clone()).unwrap_or_default());
        }

        ui.add_space(12.0);
        theme::section(ui, t.s_device);
        let mut commit = false;
        let mut open_fw = false;
        egui::Grid::new("dev_info").num_columns(2).show(ui, |ui| {
            theme::field(ui, t.name);
            let r = ui.add(egui::TextEdit::singleline(&mut self.alias_edit.1).desired_width(120.0));
            commit = r.lost_focus();
            ui.end_row();
            let Some(c) = self.ch(id) else { return };
            theme::field(ui, t.port);
            ui.label(&c.cfg.port).on_hover_text(&c.target.desc);
            ui.end_row();
            if let Some(i) = &c.info {
                theme::field(ui, t.model);
                let uid: String = i.uid.iter().rev().map(|b| format!("{b:02X}")).collect();
                ui.label(i.model_str()).on_hover_text((t.model_tip)(i.proto, &uid));
                ui.end_row();
            }
            if let Some(v) = &c.version {
                // 판만 보인다 (어떤 보드인지는 모델 줄이, 이름은 가리키면)
                theme::field(ui, t.boot);
                ui.label(v.boot.version_str()).on_hover_text(v.boot.name_str());
                ui.end_row();
                theme::field(ui, t.firm);
                // 판 · 오른쪽 끝에 업데이트 단추 (모두 받기 단추처럼). 판만 보이므로 패널을 넓히지 않는다
                ui.horizontal(|ui| {
                    ui.label(v.firm.version_str()).on_hover_text(v.firm.name_str());
                    if c.caps.firmware_update && c.state == ChState::Online {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(t.fw_update_btn).clicked() {
                                open_fw = true;
                            }
                        });
                    }
                });
                ui.end_row();
            }
        });
        if commit {
            let new = self.alias_edit.1.clone();
            self.rename(id, new);
        }
        if open_fw {
            self.open_fw(id);
        }

        ui.add_space(12.0);
        theme::section(ui, t.s_bus);
        let Some(c) = self.ch_mut(id) else { return };
        let online = c.state == ChState::Online;
        let caps = c.caps;
        let editable = online && !c.can_open;
        // 비트 타이밍 줄: 열려 있으면 장치에서 되읽은 값, 닫혀 있으면 직접 정했을 때 계산한 값 (못 만들면 Err).
        // (이름, 한 줄 값, 가리키면 자세히). 표 안에 두어 다른 줄과 같은 세로줄에 (한국어처럼 이름이 길어도)
        let timing_row: Option<Result<(&str, String, String), String>> = caps.timing.and_then(|tc| {
            let fd_brs = c.cfg.fd && c.cfg.brs;
            let shown = match (c.can_open, c.timing) {
                (true, Some(tm)) => Some(Ok((t.timing_dev, tm))),
                (true, None) => None,
                (false, _) => c.cfg.timing(Some(&tc)).transpose().map(|r| r.map(|tm| (t.timing_calc, tm))),
            };
            shown.map(|r| {
                r.map(|(what, tm)| {
                    // 한 줄: 속도 · 샘플 포인트 (data 도). 자세한 값(tq · prescaler · SJW · TDC)은 가리키면
                    let short = |p: &baram_can_proto::timing::Phase| {
                        format!(
                            "{} {:.1}%",
                            crate::settings::rate_label(p.bitrate(tc.clock)),
                            p.sample_point() as f32 / 10.0
                        )
                    };
                    let detail = |name: &str, p: &baram_can_proto::timing::Phase| {
                        format!(
                            "{name}: {} · {} tq ÷{} (1 + {} + {}) · SJW {}",
                            short(p),
                            p.tq(),
                            p.brp,
                            p.seg1,
                            p.seg2,
                            p.sjw
                        )
                    };
                    let mut text = short(&tm.nominal);
                    let mut tip = detail(t.nominal, &tm.nominal);
                    if fd_brs {
                        text += &format!(" / {}", short(&tm.data));
                        tip += &format!("\n{}", detail(t.data_rate, &tm.data));
                        if let baram_can_proto::timing::Tdc::Manual { offset, filter } = tm.tdc {
                            tip += &format!(" · TDC {offset} / {filter}");
                        }
                    }
                    tip += &format!("\n\n{}", t.timing_tip);
                    (what, text, tip)
                })
            })
        });
        let locked = ui.add_enabled_ui(editable, |ui| {
            egui::Grid::new("open").num_columns(2).show(ui, |ui| {
                if caps.modes || !online {
                    theme::field(ui, t.mode);
                    egui::ComboBox::from_id_salt("mode").selected_text(MODES[c.cfg.mode as usize % 3]).show_ui(
                        ui,
                        |ui| {
                            for (i, m) in MODES.iter().enumerate() {
                                ui.selectable_value(&mut c.cfg.mode, i as u8, *m);
                            }
                        },
                    );
                    ui.end_row();
                }
                // 비트 타이밍을 받는 장치면 표에 없는 속도 · 샘플 포인트도 (앱이 장치 범위로 계산)
                let bt = caps.timing.is_some();
                theme::field(ui, t.nominal);
                ui.horizontal(|ui| {
                    let cfg = &mut c.cfg;
                    rate_row(ui, t, "nom", (&mut cfg.nominal, &mut cfg.nominal_bps, &mut cfg.nominal_sp), false, bt)
                });
                ui.end_row();
                theme::field(ui, "FD");
                ui.horizontal(|ui| {
                    ui.add_enabled(caps.fd || !online, egui::Checkbox::new(&mut c.cfg.fd, "FD"));
                    ui.add_enabled(c.cfg.fd, egui::Checkbox::new(&mut c.cfg.brs, "BRS"));
                });
                ui.end_row();
                theme::field(ui, t.data_rate);
                ui.add_enabled_ui(c.cfg.fd && c.cfg.brs, |ui| {
                    ui.horizontal(|ui| {
                        let cfg = &mut c.cfg;
                        rate_row(ui, t, "data", (&mut cfg.data, &mut cfg.data_bps, &mut cfg.data_sp), true, bt)
                    })
                });
                ui.end_row();
                // 자동 재전송 · bus-off 복구 (장치가 고를 수 있을 때만)
                if caps.open_flags {
                    theme::field(ui, t.send_opts);
                    ui.vertical(|ui| {
                        ui.checkbox(&mut c.cfg.retransmit, t.retransmit).on_hover_text(t.retransmit_tip);
                        ui.checkbox(&mut c.cfg.bus_off_auto, t.bus_off_auto).on_hover_text(t.bus_off_auto_tip);
                    });
                    ui.end_row();
                }
                if let Some(Ok((what, text, tip))) = &timing_row {
                    theme::field(ui, what);
                    ui.label(theme::text(ui, text, Tone::Dim)).on_hover_text(tip).on_disabled_hover_text(tip);
                    ui.end_row();
                }
            });
        });
        // 열려 있으면 칸이 흐려진다: 가리키면 왜인지 (열고 닫기는 채널 줄의 Open/Close)
        if c.can_open {
            locked.response.on_disabled_hover_text(t.bus_locked);
        }
        // 비트 타이밍이 틀렸으면(못 만듦) 표 아래에 빨갛게
        if let Some(Err(e)) = &timing_row {
            theme::inset(ui, |ui| ui.label(theme::text(ui, e, Tone::Err)));
        }
        // 버스 상태 (장치가 알려 줄 때, 열려 있는 동안): 상태 · TEC · REC, 다음 줄에 마지막 오류 · bus-off 횟수 · 오류 수
        if let Some(b) = c.bus.filter(|_| c.can_open) {
            theme::divider(ui);
            let tone = bus_tone(b.state);
            egui::Grid::new("bus_state").num_columns(2).show(ui, |ui| {
                theme::field(ui, t.bus_state_row);
                ui.vertical(|ui| {
                    ui.label(theme::text(ui, format!("{}  TEC {}  REC {}", b.state.label(), b.tec, b.rec), tone))
                        .on_hover_text(t.bus_states[b.state as usize]);
                    let last = b.last.map_or("-", |k| k.label());
                    ui.label(theme::text(ui, (t.bus_detail)(last, b.bus_off, b.errors), Tone::Dim));
                });
                ui.end_row();
            });
        }

        if caps.hw_filter || !online {
            ui.add_space(12.0);
            theme::section(ui, t.s_hw_filter);
            // 늘 고칠 수 있다. 버스가 닫혀 있으면 열 때 보내고, 열려 있으면 "적용" 으로 바로 보낸다
            // (펌웨어는 열려 있을 때만 필터를 받는다).
            let range = c.cfg.filter_range;
            // 16진 칸: 앞에 흐린 0x. 폭은 확장 ID 8 자리 + 칸 안쪽 여백 (Ext 를 바꿔도 폭이 그대로)
            let hex_w = ui.fonts_mut(|f| {
                f.layout_no_wrap("W".repeat(8), egui::TextStyle::Body.resolve(ui.style()), egui::Color32::WHITE)
                    .size()
                    .x
            }) + ui.spacing().button_padding.x * 2.0
                + 4.0;
            let hex_field = |ui: &mut egui::Ui, v: &mut String| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    ui.label(theme::text(ui, "0x", Tone::Dim));
                    ui.add(egui::TextEdit::singleline(v).desired_width(hex_w));
                });
            };
            egui::Grid::new("filter").num_columns(2).show(ui, |ui| {
                theme::field(ui, t.f_type);
                ui.horizontal(|ui| {
                    ui.radio_value(&mut c.cfg.filter_range, false, "MASK");
                    ui.radio_value(&mut c.cfg.filter_range, true, "RANGE");
                });
                ui.end_row();
                theme::field(ui, if range { t.f_from } else { "ID" });
                ui.horizontal(|ui| {
                    hex_field(ui, &mut c.cfg.filter_id1);
                    ui.checkbox(&mut c.cfg.filter_ext, "Ext");
                });
                ui.end_row();
                theme::field(ui, if range { t.f_to } else { t.f_mask });
                hex_field(ui, &mut c.cfg.filter_id2);
                ui.end_row();
            });
            // 무엇을 받는지 한 줄로
            let want = c.cfg.filter();
            theme::inset(ui, |ui| match &want {
                Some(f) => ui.label(theme::text(ui, crate::settings::filter_summary(f, t), Tone::Dim)),
                None => ui.label(theme::text(ui, t.flt_bad, Tone::Err)),
            });
            ui.horizontal(|ui| {
                if c.can_open {
                    let pending =
                        want.is_some_and(|w| !c.hw_filter.is_some_and(|h| crate::settings::same_filter(&w, &h)));
                    if ui.add_enabled(pending, egui::Button::new(t.flt_apply)).clicked() {
                        if let Some(f) = want {
                            c.job(Job::CanSetFilter(f));
                        }
                    }
                    let (s, tone) = if pending { (t.flt_pending, Tone::Warn) } else { (t.flt_applied, Tone::Ok) };
                    ui.label(theme::text(ui, s, tone));
                } else {
                    theme::inset(ui, |ui| ui.label(theme::text(ui, t.flt_on_open, Tone::Dim)));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(t.flt_reset).on_hover_text(t.flt_reset_tip).clicked() {
                        let all = Filter { ftype: FilterType::Mask, id_type: IdType::Std, id1: 0, id2: 0 };
                        c.cfg.set_filter(&all);
                    }
                });
            });
        }
    }

    fn msg_table(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        // 기록 필터가 걸려 있으면 제목줄에 바로 보인다 (모르고 걸러진 기록을 보지 않게). 누르면 필터 창
        let badge = self.capture_dropped().map(|d| (t.cap_badge)(d.iter().map(|x| x.1).sum()));
        if theme::section_badge(ui, t.s_trace, badge.as_deref().map(|b| (b, Tone::Warn, t.cap_tip))) {
            self.open_capture_win();
        }
        let finder = Finder::new(&self.find);
        let paused = self.paused();
        let replay = self.replay.is_some();
        // 줄 수: (보이는 수, 전체, 가득 참). 거르는 중이면 By time 은 필터 캐시(지난 화면), By ID 는 ID 를 센다
        let (shown, total, full) = {
            let f = finder.clone().unwrap_or_default();
            let filtering = !f.is_empty() || !self.hidden.is_empty();
            let r = self.rec.lock();
            if self.s.by_id {
                let total = r.stats.len();
                let shown = if filtering {
                    r.stats.iter().filter(|(_, st)| Self::visible(&self.hidden, &f, &st.frame)).count()
                } else {
                    total
                };
                (filtering.then_some(shown), total, false)
            } else {
                let total = r.msgs.len();
                (filtering.then_some(self.rows.seqs.len()), total, total >= r.msgs.capacity())
            }
        };
        ui.horizontal_wrapped(|ui| {
            // 리플레이 중에는 아래 리플레이 막대가 재생을 맡는다
            if !replay {
                let pause = if paused { t.resume } else { t.pause };
                let hint = (t.pause_tip)(&ui.ctx().format_shortcut(&KEY_PAUSE));
                if theme::fixed_button(ui, pause, &[t.pause, t.resume]).on_hover_text(hint).clicked() {
                    self.toggle_pause();
                }
            }
            // 리플레이 중에는 지울 것이 없다 (닫기는 리플레이 막대의 ×)
            if !replay && ui.button(t.clear).clicked() {
                self.clear_trace();
            }
            if !replay {
                theme::sep(ui);
            }
            ui.selectable_value(&mut self.s.by_id, false, t.by_time);
            ui.selectable_value(&mut self.s.by_id, true, t.by_id);
            theme::sep(ui);
            ui.label(theme::text(ui, t.find.to_uppercase(), Tone::Dim));
            let mut te = egui::TextEdit::singleline(&mut self.find).hint_text(t.find_hint).desired_width(170.0);
            if finder.is_none() {
                te = te.text_color(theme::tone(ui, Tone::Err));
            }
            ui.add(te).on_hover_text(t.find_tip);
            let ids = if self.hidden.is_empty() { t.ids.to_string() } else { (t.ids_hidden)(self.hidden.len()) };
            ui.toggle_value(&mut self.show_ids, ids);
            if !self.s.by_id {
                ui.checkbox(&mut self.s.auto_scroll, t.auto_scroll);
            }
            // 기록 필터 창 (걸려 있으면 눌린 모양: 제목줄 표시와 같이 한눈에)
            theme::sep(ui);
            let active = self.rec.lock().filter.is_some();
            if ui.add(egui::Button::new(t.cap_btn).selected(active)).on_hover_text(t.cap_tip).clicked() {
                self.open_capture_win();
            }
            if paused && !replay {
                ui.label(theme::text(ui, "PAUSED", Tone::Warn));
            }
            // 오른쪽 끝: 남은 줄 수 (거르면 보이는 줄 / 전체). 최대 줄 수에 닿으면 강조색
            let n = |v: usize| fmt::count(v as u64);
            // 줄을 가리키는 동안은 그 줄의 번호: "#1,234 / 12,390 rows" (거르면 분모는 보이는 줄 수)
            let text = match (self.s.by_id, shown, self.trace_hover) {
                (false, s, Some(i)) => (t.rows_at)(&n(i), &n(s.unwrap_or(total))),
                (true, s, Some(i)) => (t.ids_at)(&n(i), &n(s.unwrap_or(total))),
                (false, None, None) => (t.rows_n)(&n(total)),
                (false, Some(s), None) => (t.rows_of)(&n(s), &n(total)),
                (true, None, None) => (t.ids_n)(&n(total)),
                (true, Some(s), None) => (t.ids_of)(&n(s), &n(total)),
            };
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let tone = if full { Tone::Warn } else { Tone::Dim };
                let tip = if full { (t.rows_full_tip)(&n(total)) } else { t.rows_tip.to_string() };
                // 자리가 모자라면(좁은 창) 줄 수는 뺀다: 왼쪽 단추와 겹쳤다 (줄 수는 상태 줄 RX · TX 로도 본다)
                let font = egui::TextStyle::Body.resolve(ui.style());
                let need = ui.painter().layout_no_wrap(text.clone(), font, egui::Color32::WHITE).size().x;
                if ui.available_width() >= need {
                    ui.label(theme::text(ui, text, tone)).on_hover_text(tip);
                }
            });
        });
        let finder = finder.unwrap_or_default();
        // 표가 이번 화면에 가리킨 줄을 다시 정한다
        self.trace_hover = None;
        if self.s.by_id {
            self.by_id_table(ui, &finder);
        } else {
            self.trace_table(ui, &finder);
        }
    }

    /// 화면 필터(숨긴 ID · Find)에 걸리지 않으면 true.
    fn visible(hidden: &BTreeSet<(bool, u32)>, finder: &Finder, f: &Frame) -> bool {
        !hidden.contains(&(f.id_type == IdType::Ext, f.id)) && finder.matches(f)
    }

    /// 표 열 크기: (글자 크기 배율, 데이터 열 최소 폭). 열 폭은 14 px 글자 기준이라 글자 크기에 맞춰 늘린다.
    /// 데이터 열은 지금까지 본 가장 긴 프레임(8 ~ 64 바이트)이 다 보이는 폭 (넘치면 표가 가로로 스크롤).
    fn table_sizes(ui: &egui::Ui, stats: &baram_can_core::stats::IdStats) -> (f32, f32) {
        let z = theme::zoom(ui);
        let max_len = stats.iter().map(|(_, s)| s.frame.len as usize).max().unwrap_or(8).clamp(8, 64);
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let w = ui.painter().layout_no_wrap("00 ".repeat(max_len), font, egui::Color32::WHITE).size().x;
        (z, w + theme::TEXT_INSET)
    }

    /// 시간 순 기록. 모든 채널 · 방향이 한 표에.
    fn trace_table(&mut self, ui: &mut egui::Ui, finder: &Finder) {
        let t = self.t();
        // 표를 그리는 동안 기록을 잠근다. 보이는 줄만 그리므로 짧다 (수신 스레드는 OS 버퍼에서 기다린다).
        let rec = self.rec.clone();
        let r = rec.lock();
        let msgs = &r.msgs;
        // 표시 줄(오류 · 놓친 것)은 끄면 걸러 내고, 찾기 · ID 숨기기로 거르는 중에도 뺀다 (ID 가 없다)
        let marks = self.s.show_marks;
        let filtering = !finder.is_empty() || !self.hidden.is_empty() || !marks;
        if filtering {
            let plain = finder.is_empty() && self.hidden.is_empty();
            let key = (finder.clone(), self.hidden_gen * 2 + marks as u64);
            self.rows.update(msgs, key, |e| {
                if e.dir.is_frame() {
                    Self::visible(&self.hidden, finder, &e.frame)
                } else {
                    marks && plain
                }
            });
        }
        let first = msgs.first_seq();
        let n = if filtering { self.rows.seqs.len() } else { msgs.len() };
        let rows = &self.rows.seqs;
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace) + 2.0;
        let rx_col = theme::tone(ui, Tone::Normal);
        let tx_col = theme::tone(ui, Tone::Info);
        let hw = self.s.show_hw_ts;
        let show_seq = self.s.show_seq;
        let names = &self.names;
        let mut hover_idx: Option<usize> = None;

        let db = &self.s.signals;
        let has_db = !db.is_empty();
        let mut heads = vec![t.h_time, "Δt ms", t.h_ch, t.h_dir, "ID"];
        // 기록 순번 열 (켜면 맨 앞). ctl 의 mark · `read --since` 와 같은 번호
        if show_seq {
            heads.insert(0, "Seq");
        }
        if has_db {
            heads.push(t.h_msg_name);
        }
        heads.extend([t.h_type, t.h_len]);
        // 줄 오른쪽 클릭 → 송신 목록에 추가. 표를 다 그린 뒤(잠금을 푼 뒤) 더한다.
        let mut add: Option<(String, Frame)> = None;
        let mut cap_add: Option<(Frame, bool)> = None;
        let mut hover: Option<graph::Highlight> = None;
        let (z, data_w) = Self::table_sizes(ui, &r.stats);
        // 좁은 창에서 오른쪽 열(데이터)이 잘리지 않게 가로로 스크롤한다
        egui::ScrollArea::horizontal().id_salt("msgs_h").auto_shrink(false).show(ui, |ui| {
            // 칸 글자를 고를 수 없게: 고를 수 있으면 글자가 마우스를 가져가 줄 강조(가리킨 줄)가 꺼진다
            ui.style_mut().interaction.selectable_labels = false;
            // 표가 흘러가는 중인가 (가리키기 강조를 쉰다)
            let moving = (self.s.auto_scroll && !r.paused) || self.replay.as_ref().is_some_and(|rp| rp.playing);
            // 그래프에서 누른 신호: (채널 번호, 확장, ID)
            let focus = self
                .focus_plot
                .as_ref()
                .and_then(|k| names.iter().find(|(_, n)| **n == k.ch).map(|(c, _)| (*c, k.ext, k.id)));
            let mut tb = TableBuilder::new(ui)
                .id_salt("msgs")
                .striped(true)
                .sense(egui::Sense::click())
                .stick_to_bottom(self.s.auto_scroll)
                // 칸 안을 가로로 쌓는다. 그래야 첫 열의 들여쓰기(add_space)가 가로로 들어간다.
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
            if show_seq {
                tb = tb.column(Column::exact(80.0 * z));
            }
            tb = tb
                .column(Column::exact(100.0 * z))
                .column(Column::exact(70.0 * z))
                .column(Column::exact(60.0 * z))
                .column(Column::exact(36.0 * z))
                .column(Column::exact(80.0 * z));
            if has_db {
                tb = tb.column(Column::exact(110.0 * z));
            }
            tb = tb.column(Column::exact(100.0 * z)).column(Column::exact(36.0 * z));
            if hw {
                heads.push("HW ts");
                tb = tb.column(Column::exact(60.0 * z));
            }
            heads.push(t.h_data);
            tb = tb.column(Column::remainder().at_least(data_w));
            tb.header(row_h, |mut h| {
                for (i, t) in heads.iter().enumerate() {
                    h.col(|ui| {
                        // 첫 열만 들인다: 위쪽 버튼 글자와 시작 위치를 맞춘다 (줄무늬 바탕은 가장자리부터).
                        if i == 0 {
                            ui.add_space(theme::TEXT_INSET);
                        }
                        theme::head(ui, t);
                    });
                }
            })
            .body(|body| {
                body.rows(row_h, n, |mut row| {
                    let seq = if filtering { rows[row.index()] } else { first + row.index() as u64 };
                    let Some(e) = msgs.get_seq(seq) else { return };
                    // 표시 줄: 방향 칸에 ERR(빨강) · LOST(노랑), 내용은 데이터 칸에
                    if !e.dir.is_frame() {
                        let (tag, tone, text) = match e.dir {
                            Dir::Err => {
                                let i = baram_can_core::log::ErrInfo::unpack(e.frame.id);
                                ("ERR", Tone::Err, (t.err_row)(i.kind_name(), i.phase == 1, i.tec, i.rec))
                            }
                            _ => ("LOST", Tone::Warn, (t.lost_row)(e.frame.id)),
                        };
                        let mut cells: Vec<String> = Vec::new();
                        if show_seq {
                            cells.push(seq.to_string());
                        }
                        cells.extend([
                            fmt::time_us(e.t_us),
                            String::new(),
                            names.get(&e.ch).cloned().unwrap_or_else(|| format!("#{}", e.ch)),
                            tag.into(),
                            String::new(),
                        ]);
                        if has_db {
                            cells.push(String::new());
                        }
                        cells.extend([String::new(), String::new()]);
                        if hw {
                            cells.push(String::new());
                        }
                        cells.push(text);
                        let dir_i = if show_seq { 4 } else { 3 };
                        let last = cells.len() - 1;
                        for (i, c) in cells.into_iter().enumerate() {
                            row.col(|ui| {
                                if i == 0 {
                                    ui.add_space(theme::TEXT_INSET);
                                }
                                let tn = if i == dir_i || i == last { tone } else { Tone::Normal };
                                ui.label(theme::text(ui, c, tn));
                            });
                        }
                        if row.response().hovered() {
                            hover_idx = Some(row.index() + 1);
                        }
                        return;
                    }
                    // 그래프에서 누른 신호의 메시지 줄
                    if focus.is_some_and(|(ch, ext, id)| {
                        e.ch == ch && e.frame.id == id && (e.frame.id_type == IdType::Ext) == ext
                    }) {
                        row.set_selected(true);
                    }
                    let col = if e.dir == Dir::Tx { tx_col } else { rx_col };
                    let mut cells = vec![];
                    if show_seq {
                        cells.push(seq.to_string());
                    }
                    cells.extend([
                        fmt::time_us(e.t_us),
                        e.dt_us.map(fmt::dt_ms).unwrap_or_default(),
                        names.get(&e.ch).cloned().unwrap_or_else(|| format!("#{}", e.ch)),
                        if e.dir == Dir::Tx { "TX".into() } else { "RX".into() },
                        fmt::id(&e.frame),
                    ]);
                    let msg = db.for_frame(&e.frame);
                    if has_db {
                        cells.push(msg.map(|m| m.name.clone()).unwrap_or_default());
                    }
                    cells.extend([fmt::kind(&e.frame).into(), e.frame.len.to_string()]);
                    if hw {
                        cells.push(e.frame.timestamp.to_string());
                    }
                    cells.push(fmt::data_hex(&e.frame));
                    let ch = cells[if show_seq { 3 } else { 2 }].clone();
                    let frame = e.frame;
                    for (i, c) in cells.into_iter().enumerate() {
                        row.col(|ui| {
                            if i == 0 {
                                ui.add_space(theme::TEXT_INSET);
                            }
                            ui.label(RichText::new(c).color(col));
                        });
                    }
                    let resp = row.response();
                    if resp.hovered() {
                        hover_idx = Some(row.index() + 1);
                    }
                    // 가리키면 그래프에서 이 메시지의 신호 띠를 강조. 표가 흘러가는 중(자동 스크롤로 받는 중 ·
                    // 리플레이 재생 중)에는 하지 않는다: 마우스 아래 줄이 계속 바뀌어 강조가 깜빡였다
                    if resp.hovered() && msg.is_some() && !moving {
                        hover = Some(graph::Highlight {
                            ch: ch.clone(),
                            ext: frame.id_type == IdType::Ext,
                            id: frame.id,
                            sig: None,
                        });
                    }
                    // 신호 정의가 있으면 마우스를 올렸을 때 해석한 값
                    if let Some(m) = msg {
                        resp.clone().on_hover_ui(|ui| {
                            ui.label(theme::text(ui, &m.name, Tone::Head));
                            for v in m.decode(frame.payload()) {
                                ui.label(RichText::new(signals::value_text(&v)).monospace());
                            }
                        });
                    }
                    resp.context_menu(|ui| {
                        if ui.button(t.add_to_tx).clicked() {
                            add = Some((ch, frame));
                            ui.close();
                        }
                        // 기록 필터에 이 ID (버림 · 이것만 남김)
                        for (label, drop) in [(t.cap_ctx_drop, true), (t.cap_ctx_keep, false)] {
                            if ui.button(label).clicked() {
                                cap_add = Some((frame, drop));
                                ui.close();
                            }
                        }
                    });
                });
            });
        });
        drop(r);
        if hover.is_some() {
            self.hover_plot = hover;
        }
        self.trace_hover = hover_idx;
        if let Some((ch, f)) = add {
            self.add_tx_from(ch, f);
        }
        if let Some((f, drop)) = cap_add {
            self.capture_add_id(&f, drop);
        }
    }

    /// ID 마다 한 줄 (채널 · 방향별). 마지막 값으로 덮어쓰고 개수 · 주기를 보인다. 최근에 바뀐 바이트는 강조.
    fn by_id_table(&mut self, ui: &mut egui::Ui, finder: &Finder) {
        let t = self.t();
        let rec = self.rec.clone();
        let r = rec.lock();
        let db = &self.s.signals;
        let has_db = !db.is_empty();
        // 줄 목록: 메시지 줄, 그리고 펼친 메시지 아래에 신호 줄 (신호 값 글자)
        // 신호 줄은 (신호 이름, 값). 이름은 Name 칸, 값은 데이터 칸 (좁은 화면에서도 값이 보이게)
        let mut lines: Vec<ByIdLine> = Vec::new();
        // 줄마다 메시지 번호 (1 부터, 신호 줄은 그 메시지의 번호): 가리킨 줄을 도구 줄에 "#3 / 6 IDs" 로
        let mut msg_no: Vec<usize> = Vec::new();
        let mut hover_idx: Option<usize> = None;
        let mut mno = 0usize;
        // 개발용 캡처(_SIGNALS)는 모두 펼친다
        let expand_all = self.shot.as_ref().is_some_and(|s| s.signals);
        for (k, st) in r.stats.iter().filter(|(_, s)| Self::visible(&self.hidden, finder, &s.frame)) {
            lines.push((k, st, None));
            mno += 1;
            msg_no.push(mno);
            if expand_all || self.expanded.contains(k) {
                if let Some(m) = db.for_frame(&st.frame) {
                    for v in m.decode(st.frame.payload()) {
                        lines.push((k, st, Some((v.signal.name.clone(), signals::value_only(&v)))));
                        msg_no.push(mno);
                    }
                }
            }
        }
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace) + 2.0;
        let rx_col = theme::tone(ui, Tone::Normal);
        let tx_col = theme::tone(ui, Tone::Info);
        let sig_col = theme::tone(ui, Tone::Ok);
        let graph_keys = &self.s.graph_keys;
        let hot = theme::tone(ui, Tone::Warn);
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let now = self.now_us();
        let names = &self.names;
        // 강조가 시간이 지나면 꺼지도록 가끔 다시 그린다.
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));

        let mut add: Option<(String, Frame)> = None;
        let mut cap_add: Option<(Frame, bool)> = None;
        let mut hover: Option<graph::Highlight> = None;
        let mut define: Option<Frame> = None;
        let mut toggle: Option<Key> = None;
        let mut pin: Option<graph::SigKey> = None;
        let mut heads = vec!["ID"];
        let (z, data_w) = Self::table_sizes(ui, &r.stats);
        egui::ScrollArea::horizontal().id_salt("by_id_h").auto_shrink(false).show(ui, |ui| {
            // 칸 글자를 고를 수 없게: 고를 수 있으면 글자가 마우스를 가져가 줄 강조(가리킨 줄)가 꺼진다
            ui.style_mut().interaction.selectable_labels = false;
            // 그래프에서 누른 신호: 그 메시지 줄과 신호 줄을 선택 표시, 누른 직후 한 번 그 줄로 스크롤
            let focus_line = |k: &Key, sig: Option<&str>| {
                self.focus_plot.as_ref().is_some_and(|f| {
                    names.get(&k.ch).is_some_and(|n| *n == f.ch)
                        && k.ext == f.ext
                        && k.id == f.id
                        && sig.is_none_or(|s| s == f.sig)
                })
            };
            let scroll_to = self
                .focus_scroll
                .then(|| {
                    lines
                        .iter()
                        .position(|(k, _, sig)| sig.is_some() && focus_line(k, sig.as_ref().map(|(n, _)| n.as_str())))
                })
                .flatten();
            let mut tb = TableBuilder::new(ui)
                .id_salt("by_id")
                .striped(true)
                .sense(egui::Sense::click())
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::exact(100.0 * z));
            if let Some(i) = scroll_to {
                tb = tb.scroll_to_row(i, Some(egui::Align::Center));
            }
            if has_db {
                heads.push(t.h_msg_name);
                tb = tb.column(Column::exact(110.0 * z));
            }
            heads.extend([t.h_ch, t.h_dir, t.h_type, t.h_len, t.h_count, t.h_cycle, t.h_data]);
            tb = tb
                .column(Column::exact(60.0 * z))
                .column(Column::exact(36.0 * z))
                .column(Column::exact(100.0 * z))
                .column(Column::exact(36.0 * z))
                .column(Column::exact(70.0 * z))
                .column(Column::exact(80.0 * z))
                .column(Column::remainder().at_least(data_w));
            tb.header(row_h, |mut h| {
                for (i, t) in heads.iter().enumerate() {
                    h.col(|ui| {
                        if i == 0 {
                            ui.add_space(theme::TEXT_INSET);
                        }
                        theme::head(ui, t);
                    });
                }
            })
            .body(|body| {
                body.rows(row_h, lines.len(), |mut row| {
                    let (k, st, sig) = &lines[row.index()];
                    let this_no = msg_no[row.index()];
                    if focus_line(k, sig.as_ref().map(|(n, _)| n.as_str())) {
                        row.set_selected(true);
                    }
                    let f = &st.frame;
                    // 신호 줄: 데이터 칸에 "이름 = 값 단위", 나머지 칸은 비움
                    if let Some((name, value)) = sig {
                        let resp_name = name.clone();
                        // ID 칸 비움, Name 칸에 신호 이름, … 데이터 칸에 값
                        row.col(|_| {});
                        row.col(|ui| {
                            ui.add_space(theme::TEXT_INSET);
                            // 그래프에 올린 신호는 그 띠의 색 ● (신호 창과 같은 표시)
                            let ch = names.get(&k.ch).map_or("", String::as_str);
                            let slot = graph_keys
                                .iter()
                                .position(|g| g.ch == ch && g.ext == k.ext && g.id == k.id && g.sig == *name);
                            match slot {
                                Some(i) => ui.label(RichText::new("●").color(theme::series(ui, i))),
                                None => ui.label(RichText::new(" ")),
                            };
                            ui.label(RichText::new(name).color(sig_col));
                        });
                        for _ in 0..heads.len() - 3 {
                            row.col(|_| {});
                        }
                        row.col(|ui| {
                            ui.label(RichText::new(value).color(sig_col));
                        });
                        // 가리키면 그래프에서 이 신호 띠를 강조
                        if row.response().hovered() {
                            hover_idx = Some(this_no);
                            hover = Some(graph::Highlight {
                                ch: names.get(&k.ch).cloned().unwrap_or_default(),
                                ext: k.ext,
                                id: k.id,
                                sig: Some(name.clone()),
                            });
                        }
                        // 신호 줄을 누르면 그래프에 올리거나 뺀다
                        if row.response().clicked() {
                            let ch = names.get(&k.ch).cloned().unwrap_or_default();
                            pin = Some(graph::SigKey { ch, ext: k.ext, id: k.id, sig: resp_name });
                        }
                        return;
                    }
                    let col = if k.dir == Dir::Tx { tx_col } else { rx_col };
                    let msg = db.for_frame(f);
                    let mark = match (msg, expand_all || self.expanded.contains(k)) {
                        (None, _) => "  ",
                        (Some(_), false) => "▸ ",
                        (Some(_), true) => "▾ ",
                    };
                    let mut cells = vec![format!("{mark}{}", fmt::id(f))];
                    if has_db {
                        cells.push(msg.map(|m| m.name.clone()).unwrap_or_default());
                    }
                    cells.extend([
                        names.get(&k.ch).cloned().unwrap_or_else(|| format!("#{}", k.ch)),
                        if k.dir == Dir::Tx { "TX".into() } else { "RX".into() },
                        fmt::kind(f).into(),
                        f.len.to_string(),
                        st.count.to_string(),
                        st.cycle_us.map(fmt::dt_ms).unwrap_or_default(),
                    ]);
                    for (i, c) in cells.into_iter().enumerate() {
                        row.col(|ui| {
                            if i == 0 {
                                ui.add_space(theme::TEXT_INSET);
                            }
                            ui.label(RichText::new(c).color(col));
                        });
                    }
                    row.col(|ui| {
                        let mut job = egui::text::LayoutJob::default();
                        for (i, b) in f.payload().iter().enumerate() {
                            let t = st.changed_us[i];
                            let c = if t != 0 && now.saturating_sub(t) < CHANGED_HOLD_US { hot } else { col };
                            let tf = egui::TextFormat { font_id: font.clone(), color: c, ..Default::default() };
                            job.append(&format!("{b:02X}"), if i == 0 { 0.0 } else { 8.0 }, tf);
                        }
                        ui.label(job);
                    });
                    let resp = row.response();
                    if resp.hovered() {
                        hover_idx = Some(this_no);
                    }
                    if resp.hovered() && msg.is_some() {
                        hover = Some(graph::Highlight {
                            ch: names.get(&k.ch).cloned().unwrap_or_default(),
                            ext: k.ext,
                            id: k.id,
                            sig: None,
                        });
                    }
                    // 신호 정의가 있는 메시지는 줄을 누르면 펼치고 접는다
                    if msg.is_some() && resp.clicked() {
                        toggle = Some(**k);
                    }
                    resp.context_menu(|ui| {
                        if ui.button(t.add_to_tx).clicked() {
                            add = Some((names.get(&k.ch).cloned().unwrap_or_default(), st.frame));
                            ui.close();
                        }
                        if ui.button(t.define_signals).clicked() {
                            define = Some(st.frame);
                            ui.close();
                        }
                        for (label, drop) in [(t.cap_ctx_drop, true), (t.cap_ctx_keep, false)] {
                            if ui.button(label).clicked() {
                                cap_add = Some((st.frame, drop));
                                ui.close();
                            }
                        }
                    });
                });
            });
        });
        drop(lines);
        drop(r);
        self.trace_hover = hover_idx;
        self.focus_scroll = false;
        if hover.is_some() {
            self.hover_plot = hover;
        }
        if let Some(k) = pin {
            self.toggle_plot(k);
        }
        if let Some(k) = toggle {
            if !self.expanded.remove(&k) {
                self.expanded.insert(k);
            }
        }
        if let Some((ch, f)) = add {
            self.add_tx_from(ch, f);
        }
        if let Some((f, drop)) = cap_add {
            self.capture_add_id(&f, drop);
        }
        if let Some(f) = define {
            self.edit_message_for(&f);
        }
    }

    /// 받은 ID 목록. 체크를 끄면 그 ID 를 Trace · By ID 에서 숨긴다 (장치 필터와는 별개).
    fn id_panel(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        if theme::section_closable(ui, t.s_ids, t.hide_panel_tip) {
            self.show_ids = false;
        }
        ui.horizontal(|ui| {
            if ui.button(t.all).clicked() {
                self.set_hidden(BTreeSet::new());
            }
            if ui.button(t.none).clicked() {
                let all = self.rec.lock().stats.iter().map(|(k, _)| (k.ext, k.id)).collect();
                self.set_hidden(all);
            }
        });
        // (ext, id) → 개수 (채널 · 방향 합). 지금은 안 보이는 숨긴 ID 도 목록에 남긴다.
        let mut ids: BTreeMap<(bool, u32), u64> = BTreeMap::new();
        for (k, st) in self.rec.lock().stats.iter() {
            *ids.entry((k.ext, k.id)).or_default() += st.count;
        }
        for h in &self.hidden {
            ids.entry(*h).or_default();
        }
        if ids.is_empty() {
            theme::inset(ui, |ui| ui.weak(t.no_frames));
        }
        egui::ScrollArea::vertical().id_salt("ids").auto_shrink(false).show(ui, |ui| {
            for ((ext, id), n) in ids {
                let mut on = !self.hidden.contains(&(ext, id));
                let label = if ext { format!("{id:08X}") } else { format!("{id:03X}") };
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut on, label).changed() {
                        if on {
                            self.hidden.remove(&(ext, id));
                        } else {
                            self.hidden.insert((ext, id));
                        }
                        self.hidden_gen += 1;
                    }
                    ui.label(theme::text(ui, n.to_string(), Tone::Dim));
                });
            }
        });
    }

    fn tx_list(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        self.sync_tx_rt();
        if theme::section_closable(ui, t.s_transmit, t.hide_panel_tip) {
            self.s.show_tx = false;
        }
        let can_send = self.any_open();
        ui.horizontal(|ui| {
            let send = egui::Button::new(t.send);
            let tip = format!("{} · {}", t.send_selected, ui.ctx().format_shortcut(&KEY_SEND));
            if ui.add_enabled(can_send, send).on_hover_text(tip).clicked() {
                self.send_selected();
            }
            let running = self.tx_rt.iter().any(|r| r.on);
            if ui.add_enabled(running, egui::Button::new(t.stop_all)).clicked() {
                self.stop_all_periodic();
            }
            if ui.button(t.add_line).clicked() {
                let mut l = self.s.tx_lines.last().cloned().unwrap_or_default();
                if let Some(c) = self.sel() {
                    l.ch = c.cfg.alias.clone();
                }
                self.s.tx_lines.push(l);
                self.sync_tx_rt();
            }
            theme::sep(ui);
            if ui.button(t.save_list).clicked() {
                self.save_tx_list();
            }
            if ui.button(t.load_list).clicked() {
                self.load_tx_list();
            }
            // 데이터 글자 칸에서 커서가 있는 바이트 번호 (지난 화면 것)
            if let Some((line, k)) = self.tx_edit.text {
                theme::sep(ui);
                ui.label(theme::text(ui, format!("#{} [0x{k:02X}] {k}", line + 1), Tone::Warn));
            }
        });
        // 고른 줄이 있으면 오른쪽에 편집 칸 (바이트 · 신호 값)
        if self.tx_cur.is_some_and(|c| c < self.s.tx_lines.len()) {
            let z = theme::zoom(ui);
            egui::Panel::right("tx_edit")
                .resizable(true)
                .default_size(330.0 * z)
                .min_size(200.0 * z)
                .max_size((ui.available_width() * 0.6).max(200.0 * z))
                .frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 10, ..Default::default() }))
                .show(ui, |ui| self.tx_editor(ui));
        }
        let open: Vec<String> = self.channels.iter().filter(|c| c.can_open).map(|c| c.cfg.alias.clone()).collect();
        let aliases: Vec<String> = self.channels.iter().map(|c| c.cfg.alias.clone()).collect();
        let cur = self.tx_cur;
        let mut act = None;
        // 가로로도 스크롤: 열이 많아 좁은 창에서 오른쪽 칸(주기 · 켬 · 개수 · ▶)에 닿을 수 있게
        // 표: 데이터 열이 남는 폭을 채운다 (오른쪽 편집 칸을 줄이면 같이 늘어난다). 좁으면 가로 스크롤.
        let z = theme::zoom(ui);
        let row_h = ui.spacing().interact_size.y + 4.0;
        let heads = [
            "#",
            t.h_sel,
            t.h_ch,
            t.h_id_hex,
            "Ext",
            "FD",
            "BRS",
            "DLC",
            t.h_data_hex,
            t.h_cycle,
            t.h_on,
            t.h_count,
            "",
            "",
        ];
        let mut text_cursor = None;
        let mut ruler_marks: Vec<(usize, f32)> = Vec::new();
        let grid_mark = self.tx_edit.grid_mark();
        egui::ScrollArea::horizontal().id_salt("txs").auto_shrink(false).show(ui, |ui| {
            let mut tb = TableBuilder::new(ui)
                .id_salt("txtable")
                .striped(true)
                .min_scrolled_height(24.0)
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
            for w in [32.0, 40.0, 92.0, 100.0, 40.0, 36.0, 44.0, 66.0] {
                tb = tb.column(Column::exact(w * z));
            }
            // clip: 안 하면 데이터 칸이 글자(64 바이트) 길이만큼 열을 넓혀 버린다
            tb = tb.column(Column::remainder().at_least(200.0 * z).clip(true));
            // 개수 열: 수 + 누가 보내나(BOARD / PC) 가 들어가게
            for w in [84.0, 36.0, 120.0, 32.0, 32.0] {
                tb = tb.column(Column::exact(w * z));
            }
            let ruler = self.tx_edit.ruler.clone();
            tb.header(row_h, |mut h| {
                for (c, name) in heads.into_iter().enumerate() {
                    h.col(|ui| {
                        theme::head(ui, name);
                        // 데이터 열: 8 바이트마다 바이트 번호 (십진수, 오른쪽 바이트 칸의 줄 번호와 같음). "00 11 22" 처럼
                        // 바이트 사이에 빈칸 하나인 글자 위치에 맞춘다. 글자 칸이 스크롤돼 있으면 그만큼 민다.
                        if c == 8 {
                            data_ruler(ui, &ruler);
                        }
                    });
                }
            })
            .body(|mut body| {
                for (i, (l, rt)) in self.s.tx_lines.iter_mut().zip(self.tx_rt.iter_mut()).enumerate() {
                    let ch_open = open.contains(&l.ch);
                    body.row(row_h, |mut row| {
                        let st = RowState {
                            aliases: &aliases,
                            ch_open,
                            editing: cur == Some(i),
                            cursor: &mut text_cursor,
                            mark: grid_mark.filter(|(l, _)| *l == i).map(|(_, k)| k),
                            ruler: &mut ruler_marks,
                        };
                        if let Some(a) = tx_row(&mut row, t, i, l, rt, st) {
                            act = Some((a, i));
                        }
                    });
                }
            });
        });
        let moved = ruler_marks.len() != self.tx_edit.ruler.len()
            || ruler_marks.iter().zip(&self.tx_edit.ruler).any(|(a, b)| a.0 != b.0 || (a.1 - b.1).abs() > 0.5);
        if moved {
            self.tx_edit.ruler = ruler_marks;
            ui.ctx().request_repaint();
        }
        if self.tx_edit.text != text_cursor {
            self.tx_edit.text = text_cursor;
            ui.ctx().request_repaint();
        }
        match act {
            Some((TxAct::Send, i)) => self.send_line(i),
            Some((TxAct::Delete, i)) => self.remove_tx_line(i),
            Some((TxAct::Edit, i)) => self.tx_cur = if cur == Some(i) { None } else { Some(i) },
            Some((TxAct::Focus, i)) => self.tx_cur = Some(i),
            None => {}
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        ui.horizontal(|ui| {
            if self.channels.is_empty() {
                theme::dot(ui, false, Tone::Dim);
                ui.label(theme::text(ui, t.no_channel, Tone::Dim));
                theme::sep(ui);
            }
            // 채널마다: ● 이름 상태 [TEC/REC] [부하 · 초당]. 채널이 많아 자리가 모자라면 부하를 빼고(짧게),
            // 그래도 모자라면 들어가는 데까지만 보이고 나머지는 "+N" (가리키면 목록).
            let now = self.rec.now_us();
            struct Item {
                on: bool,
                st: &'static str,
                tone: Tone,
                alias: String,
                tip: Option<String>,
                counts: Option<(String, Tone)>,
                load: Option<(String, Tone, f32)>,
                /// 놓친 수 (0 이 아닐 때) · 가리키면 나눈 값
                lost: Option<(String, String)>,
            }
            let items: Vec<Item> = self
                .channels
                .iter()
                .map(|c| {
                    let (on, st, tone) = c.status();
                    // 오류 카운터는 0 이 아닐 때만 (평소에는 조용히)
                    let counts = c
                        .bus
                        .filter(|b| c.can_open && (b.tec > 0 || b.rec > 0))
                        .map(|b| (format!("{}/{}", b.tec, b.rec), bus_tone(b.state)));
                    // 열린 채널: 최근 1 초 버스 부하 · 초당 프레임 수. 70 % 를 넘으면 노랑 (흔히 쓰는 설계 상한).
                    // 폭을 고정해(고정폭 글꼴) 자릿수가 바뀌어도 뒤 글자가 좌우로 흔들리지 않게 한다.
                    let load = self.rec.lock().bus.get_mut(&c.id).map(|b| (b.meter.now(now), b.meter.peak()));
                    let load = load.map(|((pct, fps), peak)| {
                        (
                            format!("{pct:>5.1}%  {fps:>5.0} fr/s"),
                            if pct > 70.0 { Tone::Warn } else { Tone::Normal },
                            peak,
                        )
                    });
                    let lost = c
                        .stat
                        .filter(|s| c.can_open && s.lost() > 0)
                        .map(|s| (format!("LOST {}", s.lost()), (t.lost_tip)(s.lost_hw, s.lost_queue, s.lost_usb)));
                    Item { on, st, tone, alias: c.cfg.alias.clone(), tip: c.bus_tip(t), counts, load, lost }
                })
                .collect();
            let font = egui::TextStyle::Body.resolve(ui.style());
            let painter = ui.painter().clone();
            let tw = |s: &str| painter.layout_no_wrap(s.to_string(), font.clone(), egui::Color32::WHITE).size().x;
            let gap = ui.spacing().item_spacing.x;
            let short_w = |i: &Item| {
                let n = 4.0 + i.counts.is_some() as u8 as f32 + i.lost.is_some() as u8 as f32;
                tw("●")
                    + tw(&i.alias)
                    + tw(i.st)
                    + i.counts.as_ref().map_or(0.0, |c| tw(&c.0))
                    + i.lost.as_ref().map_or(0.0, |l| tw(&l.0))
                    + tw("│")
                    + gap * n
            };
            let full_w = |i: &Item| short_w(i) + i.load.as_ref().map_or(0.0, |l| tw(&l.0) + gap);
            // 오른쪽에 남길 자리: 실제로 뒤에 붙을 RX · TX 와 상태 글자들 (+ 여유)
            let rest = {
                let r = self.rec.lock();
                let mut v = vec![format!("RX {}  TX {}", r.msgs.rx_count(), r.msgs.tx_count())];
                if self.replay.is_some() {
                    v.push("REPLAY".into());
                } else if r.paused {
                    v.push("PAUSED".into());
                }
                if let Some(l) = r.logger.as_ref() {
                    v.push(format!("● REC {}", l.lines));
                }
                drop(r);
                if self.ctl_active() {
                    v.push("CTL".into());
                }
                if let Some(d) = self.capture_dropped() {
                    v.push(format!("FILTER {}", d.iter().map(|x| x.1).sum::<u64>()));
                }
                let periodic = self.tx_rt.iter().filter(|r| r.on).count();
                if periodic > 0 {
                    v.push(format!("PERIODIC {periodic}"));
                }
                v.iter().map(|s| tw(s) + tw("│") + gap * 2.0).sum::<f32>() + gap * 4.0
            };
            let room = ui.available_width() - rest;
            let full = items.iter().map(full_w).sum::<f32>() <= room;
            let mut used = 0.0;
            let mut hidden: Vec<&Item> = Vec::new();
            for (k, i) in items.iter().enumerate() {
                let w = if full { full_w(i) } else { short_w(i) };
                // 마지막 하나가 아니면 "+N" 자리도 남긴다
                let more = if k + 1 < items.len() { tw("+00") + gap } else { 0.0 };
                if !full && (!hidden.is_empty() || used + w + more > room) && k > 0 {
                    hidden.push(i);
                    continue;
                }
                used += w;
                theme::dot(ui, i.on, i.tone);
                let name = ui.label(&i.alias);
                let r = ui.label(theme::text(ui, i.st, i.tone));
                if let Some(tip) = &i.tip {
                    r.on_hover_text(tip);
                }
                if let Some((c, tone)) = &i.counts {
                    let tip = i.tip.as_deref().unwrap_or("");
                    ui.label(theme::text(ui, c, *tone)).on_hover_text(format!("TEC/REC\n{tip}"));
                }
                if let Some((l, tip)) = &i.lost {
                    ui.label(theme::text(ui, l, Tone::Warn)).on_hover_text(tip);
                }
                match &i.load {
                    Some((l, tone, peak)) if full => {
                        ui.label(theme::text(ui, l, *tone)).on_hover_text((t.load_tip)(*peak));
                    }
                    // 짧게 보일 때는 이름을 가리키면 부하
                    Some((l, _, _)) => {
                        name.on_hover_text(l);
                    }
                    None => {}
                }
                theme::sep(ui);
            }
            if !hidden.is_empty() {
                let list: Vec<String> = hidden
                    .iter()
                    .map(|i| {
                        let mut s = format!("{} {}", i.alias, i.st);
                        if let Some((c, _)) = &i.counts {
                            s += &format!(" {c}");
                        }
                        if let Some((l, _)) = &i.lost {
                            s += &format!(" {l}");
                        }
                        if let Some((l, _, _)) = &i.load {
                            s += &format!("  {l}");
                        }
                        s
                    })
                    .collect();
                // 숨은 채널 중 가장 나쁜 상태의 색으로
                let tone = if hidden.iter().any(|i| i.tone == Tone::Err) {
                    Tone::Err
                } else if hidden.iter().any(|i| i.tone == Tone::Warn) {
                    Tone::Warn
                } else {
                    Tone::Dim
                };
                ui.label(theme::text(ui, format!("+{}", hidden.len()), tone)).on_hover_text(list.join("\n"));
                theme::sep(ui);
            }
            let (rx, tx, paused) = {
                let r = self.rec.lock();
                (r.msgs.rx_count(), r.msgs.tx_count(), r.paused)
            };
            ui.label(format!("RX {rx}  TX {tx}"));
            if self.replay.is_some() {
                theme::sep(ui);
                ui.label(theme::text(ui, "REPLAY", Tone::Info));
            } else if paused {
                theme::sep(ui);
                ui.label(theme::text(ui, "PAUSED", Tone::Warn));
            }
            let rec_state = self.rec.lock().logger.as_ref().map(|l| (l.lines, l.path.display().to_string()));
            if let Some((n, path)) = rec_state {
                theme::sep(ui);
                theme::dot(ui, true, Tone::Err);
                ui.label(theme::text(ui, format!("REC {n}"), Tone::Err)).on_hover_text(path);
            }
            // 외부 제어(ctl)가 최근 3 초 안에 썼으면
            if self.ctl_active() {
                theme::sep(ui);
                ui.label(theme::text(ui, "CTL", Tone::Info)).on_hover_text(t.ext_control_tip);
            }
            // 기록 필터가 걸려 있으면: 버린 수, 가리키면 규칙 · 채널마다, 누르면 창
            if let Some(d) = self.capture_dropped() {
                theme::sep(ui);
                let n: u64 = d.iter().map(|x| x.1).sum();
                let per: Vec<String> = d.iter().map(|(c, k)| format!("{c} {k}")).collect();
                let tip = format!(
                    "{}\n\n{}\n{}: {}",
                    t.cap_tip,
                    baram_can_core::capfilter::rows_to_text(&self.s.capture_rows),
                    t.cap_dropped,
                    per.join(" · ")
                );
                let r = ui.add(
                    egui::Label::new(theme::text(ui, format!("FILTER {n}"), Tone::Info)).sense(egui::Sense::click()),
                );
                if r.on_hover_text(tip).clicked() {
                    self.open_capture_win();
                }
            }
            let periodic = self.tx_rt.iter().filter(|r| r.on).count();
            if periodic > 0 {
                theme::sep(ui);
                ui.label(theme::text(ui, format!("PERIODIC {periodic}"), Tone::Info));
            }
            // 단축키 안내는 자리가 남을 때만 (좁은 창에서 왼쪽 상태 글자와 겹쳤다)
            let ctx = ui.ctx().clone();
            let hint = if self.replay.is_some() {
                t.replay_tip.to_string()
            } else {
                (t.key_hints)(
                    &ctx.format_shortcut(&KEY_PAUSE),
                    &ctx.format_shortcut(&KEY_SEND),
                    &ctx.format_shortcut(&KEY_SCAN),
                )
            };
            let font = egui::TextStyle::Body.resolve(ui.style());
            let need = ui.painter().layout_no_wrap(hint.clone(), font, egui::Color32::WHITE).size().x;
            if ui.available_width() > need + 24.0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(theme::text(ui, hint, Tone::Dim));
                });
            }
        });
    }

    fn log_panel(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        if theme::section_closable(ui, t.s_log, t.hide_panel_tip) {
            self.s.show_log = false;
        }
        ui.horizontal(|ui| {
            if ui.button(t.clear).clicked() {
                self.log.clear();
            }
        });
        egui::ScrollArea::vertical()
            .id_salt("logs")
            .stick_to_bottom(true)
            .auto_shrink(false)
            // 기본 최소 높이(64)를 고집하면 작은 로그 패널이 넘쳐 제목이 가려진다
            .min_scrolled_height(20.0)
            .show(ui, |ui| {
                theme::inset(ui, |ui| {
                    for (lvl, l) in &self.log {
                        ui.label(theme::text(ui, l, lvl_tone(*lvl)));
                    }
                });
            });
    }

    fn about(&mut self, ctx: &egui::Context) {
        let t = self.t();
        let url = env!("CARGO_PKG_REPOSITORY");
        theme::dialog(ctx, t.about_title, &mut self.show_about, t.close_btn, |ui| {
            let head = format!("baram-can-studio {}", env!("CARGO_PKG_VERSION"));
            ui.label(theme::text(ui, head, Tone::Head));
            ui.label(t.tagline);
            ui.add_space(12.0);
            let link = RichText::new(url).underline().color(theme::tone(ui, Tone::Normal));
            ui.add(egui::Hyperlink::from_label_and_url(link, url));
            ui.add_space(12.0);
            ui.label(theme::text(ui, t.font_credit, Tone::Dim));
        });
    }
}

/// 버스 상태 글자 색: 정상은 Ok, WARNING · PASSIVE 는 Warn, BUS-OFF 는 Err.
fn bus_tone(s: BusState) -> Tone {
    match s {
        BusState::Active => Tone::Ok,
        BusState::Warning | BusState::Passive => Tone::Warn,
        BusState::BusOff => Tone::Err,
    }
}

/// 속도 줄: 표 속도 (+ 비트 타이밍 장치면 `Custom` 과 kbit/s 칸, 샘플 포인트).
/// `v` = (표 번호, 직접 넣은 bit/s (0 = 표), 샘플 포인트 ‰ (0 = 자동)).
fn rate_row(ui: &mut egui::Ui, t: &i18n::Tr, id: &str, v: (&mut u8, &mut u32, &mut u16), data: bool, bt: bool) {
    let (idx, bps, sp) = v;
    // 장치 표(프로토콜 번호)에 없는 흔한 속도: CiA 301 · 다른 도구의 목록. 비트 타이밍 장치면 앱이 계산해 보낸다
    const EXTRA_NOMINAL: [u32; 5] = [10_000, 20_000, 50_000, 83_333, 800_000];
    const EXTRA_DATA: [u32; 1] = [8_000_000];
    let extra: &[u32] = if !bt {
        &[]
    } else if data {
        &EXTRA_DATA
    } else {
        &EXTRA_NOMINAL
    };
    let custom = bt && *bps > 0;
    let shown =
        if custom { crate::settings::rate_label(*bps) } else { Bitrate::ALL[(*idx as usize).min(7)].label().into() };
    // 표 속도와 추가 속도를 빠른 순으로 섞어서
    let mut list: Vec<(u32, Option<u8>)> = Bitrate::ALL
        .iter()
        .filter(|b| data || b.nominal_ok())
        .map(|b| (b.bps(), Some(*b as u8)))
        .chain(extra.iter().map(|&r| (r, None)))
        .collect();
    list.sort_by_key(|(r, _)| *r);
    egui::ComboBox::from_id_salt(id).selected_text(shown).show_ui(ui, |ui| {
        for (r, i) in &list {
            let on = match i {
                Some(i) => !custom && *idx == *i,
                None => custom && *bps == *r,
            };
            if ui.selectable_label(on, crate::settings::rate_label(*r)).clicked() {
                (*idx, *bps) = match i {
                    Some(i) => (*i, 0),
                    None => (*idx, *r),
                };
            }
        }
        // 직접 넣기: 지금 속도에서 시작 (옆 숫자 칸으로 고친다)
        if bt && ui.selectable_label(custom && !extra.contains(bps), t.rate_custom).clicked() && !custom {
            *bps = Bitrate::ALL[(*idx as usize).min(7)].bps();
        }
    });
    // 앱이 계산하는 속도면 숫자 칸 (추가 속도도 여기서 고칠 수 있다)
    if custom {
        let mut k = *bps as f64 / 1000.0;
        let max = if data { 10_000.0 } else { 1_000.0 };
        if ui.add(egui::DragValue::new(&mut k).range(10.0..=max).speed(1.0).max_decimals(3).suffix(" k")).changed() {
            *bps = (k * 1000.0).round() as u32;
        }
    }
    if bt {
        const SPS: [u16; 8] = [600, 625, 700, 750, 800, 850, 875, 900];
        let label = |v: u16| if v == 0 { t.sp_auto.to_string() } else { format!("SP {:.1}%", v as f32 / 10.0) };
        egui::ComboBox::from_id_salt((id, "sp"))
            .selected_text(label(*sp))
            .show_ui(ui, |ui| {
                ui.selectable_value(sp, 0, label(0));
                for v in SPS {
                    ui.selectable_value(sp, v, label(v));
                }
            })
            .response
            .on_hover_text(t.sp_tip);
    }
}

/// By ID 표의 한 줄: 메시지 줄이면 신호 칸이 None, 신호 줄이면 (신호 이름, 값).
type ByIdLine<'a> = (&'a Key, &'a IdStat, Option<(String, String)>);

/// 송신 목록 줄 하나의 실행 상태 (저장하지 않음).
struct TxRt {
    /// 작업 스레드가 주기 송신을 가려낼 때 쓰는 번호.
    key: u64,
    /// 보낸 개수 (작업 스레드가 올린다).
    count: Arc<AtomicU64>,
    /// 주기 송신 켬.
    on: bool,
    /// 지금 작업 스레드에 걸어 둔 주기 송신 (채널, 프레임, 주기 ms).
    sent: Option<(ChId, Frame, u32)>,
    /// 주기 송신을 누가 보내나: 장치 슬롯(true) · PC 타이머(false). 켜져 있을 때만.
    board: Option<bool>,
}

impl TxRt {
    fn new(key: u64) -> Self {
        Self { key, count: Arc::new(AtomicU64::new(0)), on: false, sent: None, board: None }
    }
}

enum TxAct {
    Send,
    Delete,
    /// 줄 번호를 눌렀다: 편집 칸 열기 / 닫기.
    Edit,
    /// 줄의 글자 칸에 들어갔다: 편집 칸이 그 줄을 따라간다.
    Focus,
}

/// 송신 표 데이터 열 머리의 바이트 번호 눈금 (8 바이트마다 `8 16 24 …`, 십진수).
/// `marks` 는 치는 중(또는 바이트 칸이 가리키는) 줄에서 잰 (바이트, 화면 x) — 글자 칸이 밀려 있어도
/// 실제 글자 바로 위에 찍는다. 없으면 밀리지 않은 칸 기준으로 셈한다 (안쪽 여백 4, 바이트당 "00 " 세 글자).
fn data_ruler(ui: &mut egui::Ui, marks: &[(usize, f32)]) {
    let cell = ui.max_rect();
    let label_end = ui.min_rect().right();
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let cw = ui.painter().layout_no_wrap("0".into(), font.clone(), egui::Color32::WHITE).size().x;
    let col = theme::tone(ui, Tone::Dim);
    let y = cell.center().y;
    let p = ui.painter().with_clip_rect(cell);
    let guess: Vec<(usize, f32)>;
    let marks = if marks.is_empty() {
        guess = (8..64).step_by(8).map(|k| (k, cell.left() + 4.0 + (k * 3) as f32 * cw)).collect();
        &guess
    } else {
        marks
    };
    for &(k, x) in marks {
        // 바이트 두 글자의 가운데에. 머리 글자와 겹치거나 열 밖이면 그리지 않는다
        let mid = x + cw;
        if mid - cw < label_end + cw || mid + cw > cell.right() {
            continue;
        }
        p.text(egui::pos2(mid, y), egui::Align2::CENTER_CENTER, k.to_string(), font.clone(), col);
    }
}

/// 송신 줄을 그릴 때 필요한 바깥 상태.
struct RowState<'a> {
    /// 채널 이름들 (채널 고르기).
    aliases: &'a [String],
    /// 이 줄의 채널이 열려 있나.
    ch_open: bool,
    /// 이 줄을 편집 칸에서 고치는 중.
    editing: bool,
    /// 데이터 글자 칸의 커서가 가리키는 바이트 (줄, 번호). 글자 칸에 있을 때만 채운다.
    cursor: &'a mut Option<(usize, usize)>,
    /// 오른쪽 바이트 칸에서 고치는(가리키는) 바이트. 데이터 글자 칸에 그 자리를 표시한다.
    mark: Option<usize>,
    /// 머리의 오프셋 눈금 자리: (바이트, 그 첫 글자의 화면 x). 치는 중이거나 가리키는 줄만 채운다.
    ruler: &'a mut Vec<(usize, f32)>,
}

fn tx_row(
    row: &mut egui_extras::TableRow<'_, '_>,
    t: &Tr,
    i: usize,
    l: &mut TxLine,
    rt: &mut TxRt,
    st: RowState<'_>,
) -> Option<TxAct> {
    let RowState { aliases, ch_open, editing, cursor, mark, ruler } = st;
    let mut act = None;
    row.col(|ui| {
        if ui.selectable_label(editing, format!("{}", i + 1)).on_hover_text(t.edit_line_tip).clicked() {
            act = Some(TxAct::Edit);
        }
    });
    row.col(|ui| {
        ui.checkbox(&mut l.selected, "");
    });
    row.col(|ui| {
        let known = aliases.contains(&l.ch);
        let ch_text =
            if known { RichText::new(&l.ch) } else { RichText::new(&l.ch).color(ui.visuals().error_fg_color) };
        egui::ComboBox::from_id_salt(("ch", i)).width(ui.available_width() - 8.0).selected_text(ch_text).show_ui(
            ui,
            |ui| {
                for a in aliases {
                    ui.selectable_value(&mut l.ch, a.clone(), a);
                }
            },
        );
    });
    row.col(|ui| {
        let h = ui.spacing().interact_size.y;
        let r = ui.add_sized([ui.available_width() - 8.0, h], egui::TextEdit::singleline(&mut l.id_hex));
        if r.gained_focus() {
            act = Some(TxAct::Focus);
        }
    });
    row.col(|ui| {
        ui.checkbox(&mut l.ext, "");
    });
    row.col(|ui| {
        ui.checkbox(&mut l.fd, "");
    });
    row.col(|ui| {
        ui.add_enabled(l.fd, egui::Checkbox::new(&mut l.brs, ""));
    });
    row.col(|ui| {
        let max_dlc = if l.fd { 15 } else { 8 };
        let dlc_before = l.dlc;
        l.dlc = l.dlc.min(max_dlc);
        egui::ComboBox::from_id_salt(("dlc", i))
            .width(ui.available_width() - 8.0)
            .selected_text(dlc_to_len(l.dlc).to_string())
            .show_ui(ui, |ui| {
                for d in 0..=max_dlc {
                    ui.selectable_value(&mut l.dlc, d, dlc_to_len(d).to_string());
                }
            });
        // 길이를 바꾸면 데이터를 그 길이로 (모자라면 00, 넘치면 자름)
        if l.dlc != dlc_before {
            l.fit_data();
        }
    });
    let ok = l.to_frame().is_ok();
    row.col(|ui| {
        let te_id = egui::Id::unique(("tx_data", i));
        let digit_at =
            |n: usize| l.data_hex.chars().enumerate().filter(|(_, c)| c.is_ascii_hexdigit()).nth(n).map(|(ci, _)| ci);
        let mark_ci = mark.and_then(|k| digit_at(2 * k));
        let w = ui.available_width() - 8.0;
        // 오른쪽 바이트 칸에서 바이트를 가리키는 동안(이 칸에서 치는 중이 아닐 때)은 같은 모양의 읽기 전용
        // 그림으로 그린다. egui 의 한 줄 입력칸은 포커스가 없으면 늘 맨 앞부터 보여서, 뒤쪽 바이트(예: 63)를
        // 보이게 밀 수 없기 때문. 누르면 입력칸으로 돌아간다.
        if let (false, Some(ci)) = (ui.memory(|m| m.has_focus(te_id)), mark_ci) {
            let h = ui.spacing().interact_size.y;
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
            let v = ui.visuals();
            let p = ui.painter();
            p.rect_filled(rect, 0.0, v.extreme_bg_color);
            p.rect_stroke(rect, 0.0, v.widgets.inactive.bg_stroke, egui::StrokeKind::Inside);
            let inner = rect.shrink2(egui::vec2(4.0, 2.0));
            let col = if ok { v.text_color() } else { v.error_fg_color };
            let font = egui::TextStyle::Body.resolve(ui.style());
            let galley = p.layout_no_wrap(l.data_hex.clone(), font, col);
            let x0 = galley.pos_from_cursor(egui::text::CCursor::new(ci)).min.x;
            let x1 = galley.pos_from_cursor(egui::text::CCursor::new(ci + 2)).min.x;
            // 그 바이트가 칸 오른쪽에 걸리게 밀되, 글자 끝을 넘지는 않게
            let off = (x1 + 8.0 - inner.width()).max(0.0).min((galley.size().x - inner.width()).max(0.0));
            let top = egui::pos2(inner.min.x - off, inner.center().y - galley.size().y / 2.0);
            *ruler = (8..64)
                .step_by(8)
                .filter_map(|k| {
                    digit_at(2 * k).map(|c| (k, top.x + galley.pos_from_cursor(egui::text::CCursor::new(c)).min.x))
                })
                .collect();
            let clip = p.with_clip_rect(inner.expand(2.0));
            clip.galley(top, galley.clone(), col);
            let mark = egui::Rect::from_min_max(
                egui::pos2(top.x + x0, top.y),
                egui::pos2(top.x + x1, top.y + galley.size().y),
            );
            clip.rect_stroke(
                mark.expand(1.0),
                0.0,
                egui::Stroke::new(1.5, theme::tone(ui, Tone::Warn)),
                egui::StrokeKind::Outside,
            );
            // 누르면 입력칸으로: 누른 자리의 글자에 커서를 둔다 (안 두면 egui 기본 자리로 가서 엉뚱한 곳이 된다)
            if resp.clicked() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let cc = galley.cursor_from_pos(pos - top);
                    let mut state = egui::text_edit::TextEditState::load(ui.ctx(), te_id).unwrap_or_default();
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(cc)));
                    state.store(ui.ctx(), te_id);
                }
                ui.memory_mut(|m| m.request_focus(te_id));
            }
            return;
        }
        let mut te = egui::TextEdit::singleline(&mut l.data_hex);
        if !ok {
            te = te.text_color(ui.visuals().error_fg_color);
        }
        let out = te.id(te_id).desired_width(w).show(ui);
        let r = out.response;
        // 치는 줄이 없으면 첫 줄의 글자 위치로 (치는 줄 · 가리키는 줄이 뒤에서 덮어쓴다)
        if r.has_focus() || ruler.is_empty() {
            // 실제 글자 위치로 (빈칸 없이 친 데이터 · 스크롤된 칸에서도 맞게)
            let digits: Vec<usize> =
                l.data_hex.chars().enumerate().filter(|(_, c)| c.is_ascii_hexdigit()).map(|(ci, _)| ci).collect();
            *ruler = (8..64)
                .step_by(8)
                .filter_map(|k| digits.get(2 * k).map(|&c| (k, c)))
                .map(|(k, c)| (k, out.galley_pos.x + out.galley.pos_from_cursor(egui::text::CCursor::new(c)).min.x))
                .collect();
        }
        // 커서가 몇 번째 바이트에 있나: 커서 앞 16진 글자 수 / 2 (공백 있든 없든)
        if r.has_focus() {
            if let Some(c) = out.cursor_range {
                let before: String = l.data_hex.chars().take(c.primary.index.into()).collect();
                let digits = before.chars().filter(char::is_ascii_hexdigit).count();
                *cursor = Some((i, digits / 2));
            }
        }
        // 데이터를 고치면 길이가 따라간다 (FD 는 들어가는 가장 작은 길이로)
        if r.changed() {
            l.fit_dlc();
        }
        if r.gained_focus() {
            act = Some(TxAct::Focus);
        }
    });
    let ok = l.to_frame().is_ok();
    row.col(|ui| {
        // 주기(ms). 0 이면 손으로만. 켠 채로 바꿔도 바로 적용된다.
        ui.add(egui::DragValue::new(&mut l.cycle_ms).range(0..=60_000).speed(1.0));
    });
    row.col(|ui| {
        let can_on = l.cycle_ms > 0 && ch_open && ok;
        ui.add_enabled(can_on || rt.on, egui::Checkbox::new(&mut rt.on, "")).on_hover_text(t.on_tip);
    });
    row.col(|ui| {
        let n = rt.count.load(Ordering::Relaxed);
        let tone = if rt.on { Tone::Info } else { Tone::Normal };
        ui.horizontal(|ui| {
            ui.label(theme::text(ui, n.to_string(), tone));
            // 켠 주기 송신을 누가 보내나 (장치가 보내면 주기가 µs 단위로 맞다)
            if let (true, Some(b)) = (rt.on, rt.board) {
                let (tag, tip) = if b { ("BOARD", t.tx_by_board) } else { ("PC", t.tx_by_pc) };
                ui.label(theme::text(ui, tag, Tone::Dim)).on_hover_text(tip);
            }
        });
    });
    row.col(|ui| {
        if ui.add_enabled(ch_open && ok, egui::Button::new("▶").small()).on_hover_text(t.send_line_tip).clicked() {
            act = Some(TxAct::Send);
        }
    });
    row.col(|ui| {
        if ui.small_button("x").clicked() {
            act = Some(TxAct::Delete);
        }
    });
    act
}

impl eframe::App for App {
    /// 캡처 모드: 마우스를 정해진 자리에 둔 것처럼 (`_POINTER`).
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some((x, y)) = self.shot.as_ref().and_then(|s| s.pointer) {
            raw.events.push(egui::Event::PointerMoved(egui::pos2(x, y)));
        }
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let want = (self.s.theme.clone(), self.s.font_px);
        if want != self.theme_applied {
            theme::apply(ctx, &theme::by_name(&self.s.theme), self.s.font_px);
            self.theme_applied = want;
        }
        self.center_window_once(ctx);
        self.drain_events();
        self.auto_reconnect(ctx);
        self.fw_tick(ctx);
        if let Some(shot) = &mut self.shot {
            shot.tick(ctx, frame.info().cpu_usage);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&KEY_SCAN)) {
            self.scan();
        }
        // Space 는 글자 입력 칸에 있을 때 공백이어야 하므로 그때는 가로채지 않는다.
        if !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_shortcut(&KEY_PAUSE)) {
            self.toggle_pause();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&KEY_SEND)) && self.any_open() {
            self.send_selected();
        }
        self.replay_logic(ctx);
        self.ctl_poll(ctx);
        self.sync_periodic();
        // 디스크 기록: 1 초마다 내리고, 쓰다가 오류가 났으면 멈춘다.
        if self.last_flush.elapsed() >= Duration::from_secs(1) {
            self.last_flush = Instant::now();
            let err = self.rec.lock().flush_logger();
            if err.is_some() {
                self.toggle_recording();
            }
        }
        if self.rec.lock().logger.is_some() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        // 주기 송신 중에는 보낸 개수가 오르는 것을 보여 주려고 가끔 다시 그린다.
        if self.tx_rt.iter().any(|r| r.on) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        // 채널이 열려 있으면 상태 줄의 부하가 줄어드는 것도 보이게 가끔 다시 그린다 (프레임이 안 와도).
        if self.any_open() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let frame = theme::panel_frame(ui);
        let bar = theme::bar_frame(ui);
        egui::Panel::top("menu").frame(bar).show(ui, |ui| self.menu_bar(ui));
        egui::Panel::top("top").frame(frame).show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("status").frame(frame).show(ui, |ui| self.status_bar(ui));
        if self.replay.is_some() {
            egui::Panel::bottom("replay").frame(frame).show(ui, |ui| self.replay_bar(ui));
        }
        // 그래프와 주고받기 (별도 창이면 그 창이 한 일을 여기서 가져간다)
        self.sync_graph();

        // 크기 예산: 가운데 트레이스에 최소 자리를 먼저 떼어 두고, 남는 것을 열린 패널끼리 비율로 나눠
        // 각자의 최대로 삼는다. 모든 패널을 끝까지 끌어도 합이 창을 넘지 않는다 (예전엔 서로 겹치거나
        // 트레이스가 사라졌다). 패널의 최소 크기는 지킨다 (`sized`).
        // 크기는 14 px 글자 기준이라 글자 크기에 맞춰 늘린다 (큰 글자에서 최소가 내용보다 작으면 넘친다)
        let z = theme::zoom(ui);
        // 그래프를 별도 창으로 뗐으면 메인 화면에는 자리를 두지 않는다
        let (log, g, sig, ids, tx) = (
            self.s.show_log,
            self.s.show_graph && !self.s.graph_detached,
            self.s.show_signals,
            self.show_ids,
            self.s.show_tx,
        );

        // ── 높이 (아래 패널: 로그 · 송신 · 그래프, 가운데 트레이스)
        // 최소는 제목만 보이는 높이: 끝까지 줄이면 제목만 남는다 (내용은 스크롤 영역 안이라 넘치지 않는다).
        // 최대는 창 높이에서 다른 패널들의 지금 높이와 트레이스 제목 자리를 뺀 것: 하나를 끝까지 밀면 트레이스가
        // 제목만 남고, 모두 밀어도 합이 창을 넘지 않는다. 지금 높이는 지난 화면에 그린 것 (`panel_h`).
        let title_h = ui.text_style_height(&egui::TextStyle::Body) + 12.0 + 18.0;
        let avail_h = ui.available_height();
        // 처음 크기: 창 높이의 비율 (처음 화면은 트레이스가 넓게)
        let first = |frac: f32| (avail_h * frac).max(title_h);
        let shown: [(&str, bool, f32); 3] =
            [("log", log, first(0.16)), ("tx", tx, first(if g { 0.2 } else { 0.3 })), ("graph", g, first(0.34))];
        let now_h = |name: &str, d: f32| self.panel_h.get(name).copied().unwrap_or(d);
        let room = (avail_h - title_h).max(0.0);
        // 창 높이가 바뀌었으면 아래 패널들도 같은 비율로 (트레이스도 같이 줄어든다).
        // 안 그러면 창을 줄일 때 패널들이 그대로 남아 트레이스만 제목까지 눌렸다.
        let ratio =
            (self.prev_avail_h > 0.0 && (avail_h - self.prev_avail_h).abs() > 0.5).then(|| avail_h / self.prev_avail_h);
        let shrink = ratio.filter(|k| *k < 1.0);
        let resize_cap = |name: &str| {
            let d = shown.iter().find(|(n, _, _)| *n == name).map_or(title_h, |s| s.2);
            shrink.map(|k| (now_h(name, d) * k).max(title_h))
        };
        let (rc_log, rc_tx, rc_graph) = (resize_cap("log"), resize_cap("tx"), resize_cap("graph"));
        // 그리는 순서(로그 → 송신 → 그래프)대로 자리를 셈한다: 최대 = 자리 - 이미 그린 패널의 높이
        // - 아직 안 그린 패널의 제목 높이. 그래서 아래 패널을 키우면 트레이스가 먼저 제목까지 줄고,
        // 그다음 위 패널(예: 송신을 키우면 그래프)이 제목까지 밀린다. 합은 늘 자리 안이다.
        let cap = |used: f32, later: usize, rc: Option<f32>| {
            let c = (room - used - later as f32 * title_h).max(title_h);
            rc.map_or(c, |r| c.min(r))
        };
        let mut used = 0.0;
        let default_h = |name: &str| shown.iter().find(|(n, _, _)| *n == name).map_or(title_h, |s| s.2);

        // ── 폭 (옆 패널: 왼쪽 · 신호 창 · ID 목록). 최소는 내용이 필요한 폭, 창이 모자라면 같은 비율로 줄인다.
        let center_min_w = 320.0 * z;
        let budget_w = (ui.available_width() - center_min_w).max(0.0);
        let (min_left, min_sig, min_ids) = (220.0 * z, 180.0 * z, 130.0 * z);
        let need_w = min_left + if sig { min_sig } else { 0.0 } + if ids { min_ids } else { 0.0 };
        let fit_w = (budget_w / need_w).min(1.0);
        // 최대 = 자기 최소 + 남는 자리의 몫 (왼쪽 4 · 신호 창 3 · ID 목록 2)
        let wsum = (4 + if sig { 3 } else { 0 } + if ids { 2 } else { 0 }) as f32;
        let extra_w = (budget_w - need_w).max(0.0);
        let w_max = |min: f32, weight: f32| min * fit_w + extra_w * weight / wsum;

        // 패널 내용이 패널보다 크면 패널이 내용에 맞춰 커지며 다른 패널을 밀거나 덮는다. 그래서 늘 스크롤 영역 안에.
        // 최소 스크롤 높이를 0 으로: 기본(64)이면 제목만 남기도록 줄였을 때 스크롤 영역이 패널을 밀어낸다.
        fn body(ui: &mut egui::Ui, id: &str, f: impl FnOnce(&mut egui::Ui)) {
            egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).min_scrolled_height(0.0).show(ui, f);
        }
        let mut heights: Vec<(&'static str, f32)> = Vec::new();
        // 창 높이가 바뀌면 원하는 높이도 같은 비율로 (안 그러면 창을 줄인 뒤 예전 높이로 되돌아가 트레이스를 눌렀다)
        if let Some(k) = ratio {
            for w in self.panel_want.values_mut() {
                *w = (*w * k).max(title_h);
            }
        }
        // 어느 패널을 끄는 중인가: 누른 자리가 그 패널 위쪽 경계(크기 손잡이) 근처면
        let (pressed, down, pos) =
            ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.interact_pos()));
        if pressed {
            self.drag_panel = pos.and_then(|p| {
                self.panel_top
                    .iter()
                    .find(|(_, r)| (p.y - r.top()).abs() < 6.0 && p.x >= r.left() && p.x <= r.right())
                    .map(|(n, _)| *n)
            });
        }
        if !down {
            // 끌기가 끝났다: 밀려 줄어든 패널은 그 높이를 새로 원하는 높이로 (되돌아가 다시 커지지 않게)
            if self.drag_panel.take().is_some() {
                for n in std::mem::take(&mut self.pushed) {
                    if let Some(&h) = self.panel_h.get(n) {
                        self.panel_want.insert(n, h);
                    }
                }
            }
        }
        // 끄는 패널을 아래로 내려 제목만 남은 뒤에도 더 내리면, 그 아래 패널들을 밀어 줄인다
        // (그래프를 내리면 송신이, 그다음 로그가 줄어든다). 아래 패널 j 의 최대 = j 의 바닥 - 마우스 높이
        // - (끄는 패널부터 j 바로 위까지 패널들의 제목 높이). 마우스가 다시 올라가면 기억한 높이로 돌아온다.
        let order: Vec<&'static str> =
            [("log", log), ("tx", tx), ("graph", g)].into_iter().filter(|(_, on)| *on).map(|(n, _)| n).collect();
        let mut push_cap: HashMap<&'static str, f32> = HashMap::new();
        if let (Some(d), Some(p)) = (self.drag_panel, pos) {
            if let Some(i) = order.iter().position(|n| *n == d) {
                for (j, name) in order.iter().enumerate().take(i) {
                    if let Some(r) = self.panel_top.get(name) {
                        let c = r.bottom() - p.y - title_h * (i - j) as f32;
                        push_cap.insert(name, c.max(title_h));
                    }
                }
            }
        }
        let pushed = |name: &str, max: f32| push_cap.get(name).map_or(max, |c| max.min(*c));
        // 이번 끌기에서 밀려 원하는 높이보다 작아진 패널 (끌기가 끝나면 그 높이를 기억한다)
        self.pushed = push_cap
            .iter()
            .filter(|(n, c)| self.panel_want.get(*n).is_some_and(|w| **c < *w - 0.5))
            .map(|(n, _)| *n)
            .collect();

        if log {
            let p = egui::Panel::bottom("log").frame(frame).default_size(default_h("log"));
            let max = pushed("log", cap(used, tx as usize + g as usize, rc_log));
            let p = self.restore(self.sized(p, title_h, max), "log", max);
            let r = p.show(ui, |ui| body(ui, "log_body", |ui| self.log_panel(ui)));
            used += r.response.rect.height();
            self.note_panel("log", r.response.rect);
            heights.push(("log", r.response.rect.height()));
        }
        let p = egui::Panel::left("left").frame(frame).default_size(300.0 * z);
        self.sized(p, min_left * fit_w, w_max(min_left, 4.0))
            .show(ui, |ui| body(ui, "left_scroll", |ui| self.left_panel(ui)));
        // 송신 패널은 끌 수 있다 (View > Transmit panel): 받기만 볼 때 트레이스를 넓게
        if tx {
            let p = egui::Panel::bottom("tx").frame(frame).default_size(default_h("tx"));
            let max = pushed("tx", cap(used, g as usize, rc_tx));
            let p = self.restore(self.sized(p, title_h, max), "tx", max);
            let r = p.show(ui, |ui| body(ui, "tx_body", |ui| self.tx_list(ui)));
            used += r.response.rect.height();
            self.note_panel("tx", r.response.rect);
            heights.push(("tx", r.response.rect.height()));
        }
        // 그래프는 송신 표 위, 트레이스 바로 아래. 작으면 한 줄 요약으로 줄어든다.
        if g {
            let p = egui::Panel::bottom("graph").frame(frame).default_size(default_h("graph"));
            let max = cap(used, 0, rc_graph);
            let p = self.restore(self.sized(p, title_h, max), "graph", max);
            let r = p.show(ui, |ui| body(ui, "graph_body", |ui| self.graph_panel(ui)));
            self.note_panel("graph", r.response.rect);
            heights.push(("graph", r.response.rect.height()));
        }
        if sig {
            let p = egui::Panel::right("signals").frame(frame).default_size(280.0 * z);
            self.sized(p, min_sig * fit_w, w_max(min_sig, 3.0))
                .show(ui, |ui| body(ui, "sig_body", |ui| self.signal_panel(ui)));
        }
        if ids {
            let p = egui::Panel::right("ids").frame(frame).default_size(170.0 * z);
            self.sized(p, min_ids * fit_w, w_max(min_ids, 2.0))
                .show(ui, |ui| body(ui, "ids_body", |ui| self.id_panel(ui)));
        }
        self.prev_avail_h = avail_h;
        // 다음 화면의 최대 계산용. 바뀌었으면 한 번 더 그린다 (끄는 동안 다른 패널의 최대가 따라오게)
        for (n, h) in heights {
            if self.panel_h.get(n).is_none_or(|old| (old - h).abs() > 0.5) {
                self.panel_h.insert(n, h);
                ui.ctx().request_repaint();
            }
        }
        let central = theme::central_frame(ui);
        egui::CentralPanel::default().frame(central).show(ui, |ui| self.msg_table(ui));
        self.about(&ui.ctx().clone());
        self.fw_dialog(&ui.ctx().clone());
        self.capture_dialog(&ui.ctx().clone());
        self.signal_editor(&ui.ctx().clone());
        self.graph_window(&ui.ctx().clone());
        // TRACE · 신호 창에서 가리킨 신호를 그래프가 다음 화면에 강조한다
        let mut hl = self.hover_plot.take();
        // 개발용 캡처: 가리킨 것처럼 (채널:ID:신호)
        if let Some(h) = self.shot.as_ref().and_then(|s| s.hover.as_deref()) {
            let mut p = h.split(':');
            if let (Some(ch), Some(id)) = (p.next(), p.next().and_then(|i| u32::from_str_radix(i, 16).ok())) {
                hl = Some(graph::Highlight { ch: ch.into(), ext: id > 0x7FF, id, sig: p.next().map(str::to_string) });
            }
        }
        let changed = {
            let mut v = self.gv.lock();
            let changed = v.graph.highlight != hl;
            v.graph.highlight = hl;
            changed
        };
        if changed {
            ui.ctx().request_repaint();
            // 별도 창이면 그 창도 다시 그린다 (자기 주기로 그리므로)
            ui.ctx().request_repaint_of(signals::graph_viewport());
        }
    }

    /// 끝날 때 디스크 기록을 닫는다 (ASC 끝 줄, 버퍼 내리기).
    fn on_exit(&mut self) {
        if let Some((path, n, _)) = self.rec.lock().stop_logging() {
            eprintln!("recorded {n} frames to {}", path.display());
        }
    }

    /// 캡처 모드에서는 패널 크기 같은 화면 상태도 저장하지 않는다 (캡처가 사용자 배치를 바꾸지 않게).
    fn persist_egui_memory(&self) -> bool {
        self.shot.is_none()
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        // 캡처 모드에서는 테마를 바꿔 띄우므로 저장하지 않는다.
        if self.shot.is_some() {
            return;
        }
        for c in &self.channels {
            self.s.remember(&c.cfg);
        }
        eframe::set_value(storage, KEY, &self.s);
    }
}

/// 화면 필터(Find · 숨긴 ID)에 걸린 줄의 순번. 매 프레임 전체를 다시 훑지 않고 새로 들어온 줄만 검사한다.
/// 필터가 바뀌면(찾을 글자 · 숨긴 ID 세대) 처음부터 다시 만든다. 버려진 줄(링 버퍼 앞)은 앞에서 뺀다.
#[derive(Default)]
struct RowCache {
    key: Option<(Finder, u64)>,
    seqs: VecDeque<u64>,
    /// 여기까지(이 순번 앞까지) 검사했다.
    scanned: u64,
}

impl RowCache {
    fn update(&mut self, msgs: &MsgLog, key: (Finder, u64), visible: impl Fn(&baram_can_core::log::Entry) -> bool) {
        let first = msgs.first_seq();
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.seqs.clear();
            self.scanned = first;
        }
        while self.seqs.front().is_some_and(|&s| s < first) {
            self.seqs.pop_front();
        }
        // 리플레이가 뒤로 갔으면 잘린 줄을 뺀다
        let next = msgs.next_seq();
        if self.scanned > next {
            while self.seqs.back().is_some_and(|&s| s >= next) {
                self.seqs.pop_back();
            }
            self.scanned = next;
        }
        for seq in self.scanned.max(first)..msgs.next_seq() {
            if msgs.get_seq(seq).is_some_and(&visible) {
                self.seqs.push_back(seq);
            }
        }
        self.scanned = msgs.next_seq();
    }
}
