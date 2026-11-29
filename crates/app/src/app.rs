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
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use baram_can_core::fmt;
use baram_can_core::fmt::Finder;
use baram_can_core::log::{Dir, MsgLog};
use baram_can_core::stats::{IdStat, Key};
use baram_can_core::txlist::TxLine;
use baram_can_proto::boot::VersionResp;
use baram_can_proto::can::{dlc_to_len, Bitrate, Frame, IdType};
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};

use crate::backend::{self, Caps, ChId, Event, EventBus, Job, Lvl, Target};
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
    can_open: bool,
}

impl Channel {
    fn job(&self, j: Job) {
        let _ = self.jobs.send(j);
    }

    /// (장치가 살아 있나, 상태 글자, 색)
    fn status(&self) -> (bool, &'static str, Tone) {
        match (self.state, self.can_open) {
            (ChState::Connecting, _) => (false, "CONNECTING", Tone::Info),
            (ChState::Offline, _) => (false, "OFFLINE", Tone::Err),
            (ChState::Online, true) => (true, "OPEN", Tone::Ok),
            (ChState::Online, false) => (true, "CLOSED", Tone::Normal),
        }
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
    t0: Instant,
    repeat: Option<Instant>,
    theme_applied: (String, f32),
    show_about: bool,
    /// 개발용 캡처 (`BARAM_CAN_SCREENSHOT`). 있으면 화면을 저장하고 끝난다.
    shot: Option<dev::Shot>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut s: Settings = cc.storage.and_then(|st| eframe::get_value(st, KEY)).unwrap_or_default();
        let shot = dev::Shot::from_env();
        if let Some(t) = shot.as_ref().and_then(|s| s.theme.clone()) {
            s.theme = t;
        }
        s.theme = theme::by_name(&s.theme).name.into();
        theme::install_fonts(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let rec = Shared::new(s.trace_rows);
        let (bus, events) = backend::event_bus(rec.clone(), move || ctx.request_repaint());
        let mut app = Self {
            rec,
            rows: RowCache::default(),
            find: String::new(),
            hidden: BTreeSet::new(),
            hidden_gen: 0,
            show_ids: false,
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
            t0: Instant::now(),
            repeat: None,
            theme_applied: (String::new(), 0.0),
            show_about: false,
            shot,
        };
        app.scan();
        app.apply_shot_options();
        app
    }

    /// 개발용 캡처 옵션: 가짜 기록, 수신 표 보기.
    fn apply_shot_options(&mut self) {
        let Some(shot) = &self.shot else { return };
        let (demo, view) = (shot.demo, shot.view.clone().unwrap_or_default());
        if let Some(f) = &shot.find {
            self.find = f.clone();
        }
        if let Some(l) = &shot.lang {
            self.s.lang = l.clone();
        }
        self.show_about = shot.menu.as_deref().is_some_and(|m| m.eq_ignore_ascii_case("about"));
        self.s.by_id = view.starts_with("byid");
        self.show_ids = view.contains("+ids");
        if demo > 0 {
            self.demo_channels();
            let mut r = self.rec.lock();
            for (t, ch, dir, f) in dev::demo_frames_n(demo) {
                r.record(t, ch, dir, f);
            }
        }
    }

    /// 캡처용: 장치 두 대가 연결되어 열려 있는 모습 (작업 스레드 없이 겉모습만). 송신 목록 · 로그도 채운다.
    fn demo_channels(&mut self) {
        let caps = Caps { fd: true, hw_filter: true, modes: true, firmware_update: true, led: true };
        let ports = ["/dev/cu.usbmodem1101", "/dev/cu.usbmodem1201"];
        for (i, port) in ports.into_iter().enumerate() {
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
            self.names.insert(id, alias);
            self.channels.push(Channel {
                id,
                cfg,
                target,
                jobs,
                state: ChState::Online,
                caps,
                version: dev::demo_version().map(Box::new),
                can_open: true,
            });
        }
        self.sel_ch = Some(1);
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

    /// 지금 언어의 화면 문구.
    fn t(&self) -> &'static Tr {
        i18n::tr(&self.s.lang)
    }

    fn now_ms(&self) -> u64 {
        self.t0.elapsed().as_millis() as u64
    }

    fn clear_trace(&mut self) {
        self.rec.lock().clear();
    }

    fn paused(&self) -> bool {
        self.rec.lock().paused
    }

    fn toggle_pause(&mut self) {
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
        let t = fmt::time_ms(self.now_ms());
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
        self.names.insert(id, cfg.alias.clone());
        self.s.last_port = t.name.clone();
        self.channels.push(Channel {
            id,
            cfg,
            target: t,
            jobs,
            state: ChState::Connecting,
            caps: Caps::default(),
            version: None,
            can_open: false,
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
        self.names.insert(id, new.clone());
        self.logln(Lvl::Info, format!("{old}: renamed to {new}"));
    }

    fn drain_events(&mut self) {
        while let Ok((id, ev)) = self.events.try_recv() {
            let name = self.name(id);
            match ev {
                Event::Log(lvl, s) => self.logln(lvl, format!("{name}: {s}")),
                Event::DeviceLog(s) => self.logln(Lvl::Info, format!("{name}: dev: {}", s.trim_end())),
                Event::Connected { target, caps, version } => {
                    self.logln(Lvl::Ok, format!("{name}: connected {} ({})", target.name, target.kind.label()));
                    if let Some(c) = self.ch_mut(id) {
                        c.state = ChState::Online;
                        c.caps = caps;
                        c.version = version;
                        c.target = target;
                    }
                }
                Event::Disconnected => {
                    let was = self.ch(id).map(|c| c.state);
                    if let Some(c) = self.ch_mut(id) {
                        c.state = ChState::Offline;
                        c.can_open = false;
                        c.version = None;
                    }
                    if was == Some(ChState::Online) {
                        self.logln(Lvl::Warn, format!("{name}: disconnected"));
                    }
                }
                Event::CanOpened(o) => {
                    if let Some(c) = self.ch_mut(id) {
                        c.can_open = o;
                    }
                }
                Event::CanFilter(f) => {
                    if let Some(c) = self.ch_mut(id) {
                        c.cfg.set_filter(&f);
                    }
                }
            }
        }
    }

    fn any_open(&self) -> bool {
        self.channels.iter().any(|c| c.can_open)
    }

    /// 고른 줄을 각자의 채널로 보낸다. `manual` 이 아니면(Repeat) 오류를 로그에 찍지 않는다.
    fn send_selected(&mut self, manual: bool) {
        let mut out = Vec::new();
        let mut errs = Vec::new();
        for (i, l) in self.s.tx_lines.iter().enumerate().filter(|(_, l)| l.selected) {
            let n = i + 1;
            let Some(c) = self.channels.iter().find(|c| c.cfg.alias == l.ch) else {
                errs.push(format!("tx line {n}: no channel '{}'", l.ch));
                continue;
            };
            if !c.can_open {
                errs.push(format!("tx line {n}: {} is not open", l.ch));
                continue;
            }
            match l.to_frame() {
                Ok(f) => out.push((c.id, f)),
                Err(e) => errs.push(format!("tx line {n}: {e:?}")),
            }
        }
        if manual {
            for e in errs {
                self.logln(Lvl::Err, e);
            }
        }
        for (id, f) in out {
            let t = self.rec.now_us();
            self.rec.lock().record(t, id, Dir::Tx, f);
            if let Some(c) = self.ch(id) {
                c.job(Job::CanSend(f));
            }
        }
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
                self.channel_actions(ui, Some(m));
                theme::menu_sep(ui);
                let send =
                    egui::Button::new(m.item(t.send_selected)).shortcut_text(ui.ctx().format_shortcut(&KEY_SEND));
                if ui.add_enabled(self.any_open(), send).clicked() {
                    self.send_selected(true);
                }
            });
            theme::menu_top(ui, t.m_trace, true, force("Trace"), |ui, m| {
                let pause = egui::Button::new(m.item(if self.paused() { t.resume } else { t.pause }))
                    .shortcut_text(ui.ctx().format_shortcut(&KEY_PAUSE));
                if ui.add(pause).clicked() {
                    self.toggle_pause();
                }
                if ui.button(m.item(t.clear)).clicked() {
                    self.clear_trace();
                }
                theme::menu_sep(ui);
                m.radio(ui, &mut self.s.by_id, false, t.by_time);
                m.radio(ui, &mut self.s.by_id, true, t.by_id);
                theme::menu_sep(ui);
                m.check(ui, &mut self.s.auto_scroll, t.auto_scroll);
                m.check(ui, &mut self.show_ids, t.id_list);
                m.check(ui, &mut self.s.show_hw_ts, t.hw_ts_column);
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
                m.check(ui, &mut self.s.show_log, t.log_panel);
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
    fn channel_actions(&mut self, ui: &mut egui::Ui, menu: Option<theme::Menu>) {
        let t = self.t();
        let l = |s: &str| menu.map_or_else(|| s.to_string(), |m| m.item(s));
        let Some((id, state, led)) = self.sel().map(|c| (c.id, c.state, c.caps.led)) else {
            ui.add_enabled(false, egui::Button::new(l(t.remove)));
            return;
        };
        let online = state == ChState::Online;
        if state == ChState::Offline {
            if ui.button(l(t.reconnect)).clicked() {
                self.reconnect(id);
            }
        } else if ui.add_enabled(online, egui::Button::new(l(t.disconnect))).clicked() {
            if let Some(c) = self.ch(id) {
                c.job(Job::Disconnect);
            }
        }
        if ui.button(l(t.remove)).clicked() {
            self.remove_channel(id);
        }
        if online && led && ui.button(l(t.blink_led)).clicked() {
            if let Some(c) = self.ch(id) {
                c.job(Job::Led);
            }
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        ui.horizontal(|ui| {
            theme::field(ui, t.device);
            let used: Vec<bool> = self.targets.iter().map(|t| self.is_added(&t.name)).collect();
            let text = |t: &Target, used: bool| {
                format!("{} [{}]{}", t.name, t.kind.label(), if used { " (added)" } else { "" })
            };
            let label = self
                .targets
                .get(self.sel_target)
                .map(|t| text(t, used[self.sel_target]))
                .unwrap_or_else(|| t.no_device.into());
            egui::ComboBox::from_id_salt("dev").width(360.0).selected_text(label).show_ui(ui, |ui| {
                for (i, t) in self.targets.iter().enumerate() {
                    ui.add_enabled_ui(!used[i], |ui| {
                        ui.selectable_value(&mut self.sel_target, i, text(t, used[i])).on_hover_text(&t.desc);
                    });
                }
            });
            if ui.button(t.scan).clicked() {
                self.scan();
            }
            if ui.add_enabled(self.target_addable(), egui::Button::new(t.add)).clicked() {
                self.add_selected();
            }
        });
    }

    fn left_panel(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        theme::section(ui, t.s_channels);
        if self.channels.is_empty() {
            theme::inset(ui, |ui| ui.weak(t.no_channel_hint));
        }
        let mut pick = None;
        for c in &self.channels {
            let (on, st, t) = c.status();
            ui.horizontal(|ui| {
                theme::dot(ui, on, t);
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                    let text = format!("{:<6} {:<10} {}", c.cfg.alias, st, c.cfg.port_short());
                    let r = ui.selectable_label(self.sel_ch == Some(c.id), text).on_hover_text(&c.target.desc);
                    if r.clicked() {
                        pick = Some(c.id);
                    }
                });
            });
        }
        if pick.is_some() {
            self.sel_ch = pick;
        }
        ui.horizontal(|ui| self.channel_actions(ui, None));

        let Some(id) = self.sel_ch.filter(|id| self.ch(*id).is_some()) else { return };
        if self.alias_edit.0 != id {
            self.alias_edit = (id, self.ch(id).map(|c| c.cfg.alias.clone()).unwrap_or_default());
        }

        ui.add_space(12.0);
        theme::section(ui, t.s_device);
        let mut commit = false;
        egui::Grid::new("dev_info").num_columns(2).show(ui, |ui| {
            theme::field(ui, t.name);
            let r = ui.add(egui::TextEdit::singleline(&mut self.alias_edit.1).desired_width(120.0));
            commit = r.lost_focus();
            ui.end_row();
            let Some(c) = self.ch(id) else { return };
            theme::field(ui, t.port);
            ui.label(&c.cfg.port).on_hover_text(&c.target.desc);
            ui.end_row();
            if let Some(v) = &c.version {
                theme::field(ui, t.boot);
                ui.label(format!("{} {}", v.boot.name_str(), v.boot.version_str()));
                ui.end_row();
                theme::field(ui, t.firm);
                ui.label(format!("{} {}", v.firm.name_str(), v.firm.version_str()));
                ui.end_row();
            }
        });
        if commit {
            let new = self.alias_edit.1.clone();
            self.rename(id, new);
        }

        ui.add_space(12.0);
        theme::section(ui, t.s_bus);
        let Some(c) = self.ch_mut(id) else { return };
        let online = c.state == ChState::Online;
        let caps = c.caps;
        let editable = online && !c.can_open;
        ui.add_enabled_ui(editable, |ui| {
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
                theme::field(ui, t.nominal);
                rate_combo(ui, "nom", &mut c.cfg.nominal, true);
                ui.end_row();
                theme::field(ui, "FD");
                ui.horizontal(|ui| {
                    ui.add_enabled(caps.fd || !online, egui::Checkbox::new(&mut c.cfg.fd, "FD"));
                    ui.add_enabled(c.cfg.fd, egui::Checkbox::new(&mut c.cfg.brs, "BRS"));
                });
                ui.end_row();
                theme::field(ui, t.data_rate);
                ui.add_enabled_ui(c.cfg.fd && c.cfg.brs, |ui| rate_combo(ui, "data", &mut c.cfg.data, false));
                ui.end_row();
            });
        });
        ui.horizontal(|ui| {
            if !c.can_open {
                if ui.add_enabled(online, egui::Button::new(t.open)).clicked() {
                    c.job(Job::CanOpen(c.cfg.open_opt()));
                }
            } else if ui.button(t.close).clicked() {
                c.job(Job::CanClose);
            }
            let (_, st, t) = c.status();
            ui.label(theme::text(ui, st, t));
        });

        if caps.hw_filter || !online {
            ui.add_space(12.0);
            theme::section(ui, t.s_hw_filter);
            let mut bad = false;
            ui.add_enabled_ui(c.can_open, |ui| {
                egui::Grid::new("filter").num_columns(2).show(ui, |ui| {
                    theme::field(ui, t.f_type);
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut c.cfg.filter_range, false, "MASK");
                        ui.radio_value(&mut c.cfg.filter_range, true, "RANGE");
                    });
                    ui.end_row();
                    theme::field(ui, "ID");
                    ui.checkbox(&mut c.cfg.filter_ext, "Ext");
                    ui.end_row();
                    theme::field(ui, if c.cfg.filter_range { t.f_from } else { "ID" });
                    ui.text_edit_singleline(&mut c.cfg.filter_id1);
                    ui.end_row();
                    theme::field(ui, if c.cfg.filter_range { t.f_to } else { t.f_mask });
                    ui.text_edit_singleline(&mut c.cfg.filter_id2);
                    ui.end_row();
                });
                ui.horizontal(|ui| {
                    if ui.button(t.set).clicked() {
                        match c.cfg.filter() {
                            Some(f) => c.job(Job::CanSetFilter(f)),
                            None => bad = true,
                        }
                    }
                    if ui.button(t.get).clicked() {
                        c.job(Job::CanGetFilter);
                    }
                });
            });
            if bad {
                let name = self.name(id);
                self.logln(Lvl::Err, format!("{name}: filter: bad hex"));
            }
        }
    }

    fn msg_table(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        theme::section(ui, t.s_trace);
        let finder = Finder::new(&self.find);
        let paused = self.paused();
        ui.horizontal(|ui| {
            let pause = if paused { t.resume } else { t.pause };
            let hint = (t.pause_tip)(&ui.ctx().format_shortcut(&KEY_PAUSE));
            if ui.button(pause).on_hover_text(hint).clicked() {
                self.toggle_pause();
            }
            if ui.button(t.clear).clicked() {
                self.clear_trace();
            }
            theme::sep(ui);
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
            if paused {
                ui.label(theme::text(ui, "PAUSED", Tone::Warn));
            }
        });
        let finder = finder.unwrap_or_default();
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

    /// 시간 순 기록. 모든 채널 · 방향이 한 표에.
    fn trace_table(&mut self, ui: &mut egui::Ui, finder: &Finder) {
        let t = self.t();
        // 표를 그리는 동안 기록을 잠근다. 보이는 줄만 그리므로 짧다 (수신 스레드는 OS 버퍼에서 기다린다).
        let rec = self.rec.clone();
        let r = rec.lock();
        let msgs = &r.msgs;
        let filtering = !finder.is_empty() || !self.hidden.is_empty();
        if filtering {
            self.rows.update(msgs, (finder.clone(), self.hidden_gen), |f| Self::visible(&self.hidden, finder, f));
        }
        let first = msgs.first_seq();
        let n = if filtering { self.rows.seqs.len() } else { msgs.len() };
        let rows = &self.rows.seqs;
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace) + 2.0;
        let rx_col = theme::tone(ui, Tone::Normal);
        let tx_col = theme::tone(ui, Tone::Info);
        let hw = self.s.show_hw_ts;
        let names = &self.names;

        let mut heads = vec![t.h_time, "Δt ms", t.h_ch, t.h_dir, "ID", t.h_type, t.h_len];
        let mut tb = TableBuilder::new(ui)
            .id_salt("msgs")
            .striped(true)
            .stick_to_bottom(self.s.auto_scroll)
            // 칸 안을 가로로 쌓는다. 그래야 첫 열의 들여쓰기(add_space)가 가로로 들어간다.
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(100.0))
            .column(Column::exact(70.0))
            .column(Column::exact(60.0))
            .column(Column::exact(36.0))
            .column(Column::exact(80.0))
            .column(Column::exact(100.0))
            .column(Column::exact(36.0));
        if hw {
            heads.push("HW ts");
            tb = tb.column(Column::exact(60.0));
        }
        heads.push(t.h_data);
        tb = tb.column(Column::remainder());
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
                let col = if e.dir == Dir::Tx { tx_col } else { rx_col };
                let mut cells = vec![
                    fmt::time_us(e.t_us),
                    e.dt_us.map(fmt::dt_ms).unwrap_or_default(),
                    names.get(&e.ch).cloned().unwrap_or_else(|| format!("#{}", e.ch)),
                    if e.dir == Dir::Tx { "TX".into() } else { "RX".into() },
                    fmt::id(&e.frame),
                    fmt::kind(&e.frame).into(),
                    e.frame.len.to_string(),
                ];
                if hw {
                    cells.push(e.frame.timestamp.to_string());
                }
                cells.push(fmt::data_hex(&e.frame));
                for (i, c) in cells.into_iter().enumerate() {
                    row.col(|ui| {
                        if i == 0 {
                            ui.add_space(theme::TEXT_INSET);
                        }
                        ui.label(RichText::new(c).color(col));
                    });
                }
            });
        });
    }

    /// ID 마다 한 줄 (채널 · 방향별). 마지막 값으로 덮어쓰고 개수 · 주기를 보인다. 최근에 바뀐 바이트는 강조.
    fn by_id_table(&mut self, ui: &mut egui::Ui, finder: &Finder) {
        let t = self.t();
        let rec = self.rec.clone();
        let r = rec.lock();
        let rows: Vec<(&Key, &IdStat)> =
            r.stats.iter().filter(|(_, s)| Self::visible(&self.hidden, finder, &s.frame)).collect();
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace) + 2.0;
        let rx_col = theme::tone(ui, Tone::Normal);
        let tx_col = theme::tone(ui, Tone::Info);
        let hot = theme::tone(ui, Tone::Warn);
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let now = self.rec.now_us();
        let names = &self.names;
        // 강조가 시간이 지나면 꺼지도록 가끔 다시 그린다.
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));

        TableBuilder::new(ui)
            .id_salt("by_id")
            .striped(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(90.0))
            .column(Column::exact(60.0))
            .column(Column::exact(36.0))
            .column(Column::exact(100.0))
            .column(Column::exact(36.0))
            .column(Column::exact(70.0))
            .column(Column::exact(80.0))
            .column(Column::remainder())
            .header(row_h, |mut h| {
                for (i, t) in
                    ["ID", t.h_ch, t.h_dir, t.h_type, t.h_len, t.h_count, t.h_cycle, t.h_data].into_iter().enumerate()
                {
                    h.col(|ui| {
                        if i == 0 {
                            ui.add_space(theme::TEXT_INSET);
                        }
                        theme::head(ui, t);
                    });
                }
            })
            .body(|body| {
                body.rows(row_h, rows.len(), |mut row| {
                    let (k, st) = rows[row.index()];
                    let col = if k.dir == Dir::Tx { tx_col } else { rx_col };
                    let f = &st.frame;
                    let cells = [
                        fmt::id(f),
                        names.get(&k.ch).cloned().unwrap_or_else(|| format!("#{}", k.ch)),
                        if k.dir == Dir::Tx { "TX".into() } else { "RX".into() },
                        fmt::kind(f).into(),
                        f.len.to_string(),
                        st.count.to_string(),
                        st.cycle_us.map(fmt::dt_ms).unwrap_or_default(),
                    ];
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
                });
            });
    }

    /// 받은 ID 목록. 체크를 끄면 그 ID 를 Trace · By ID 에서 숨긴다 (장치 필터와는 별개).
    fn id_panel(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        theme::section(ui, t.s_ids);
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
        theme::section(ui, t.s_transmit);
        let can_send = self.any_open();
        ui.horizontal(|ui| {
            if ui.add_enabled(can_send, egui::Button::new(t.send)).clicked() {
                self.send_selected(true);
            }
            let rep = if self.repeat.is_some() { t.stop } else { t.repeat };
            if ui.add_enabled(can_send, egui::Button::new(rep)).clicked() {
                self.repeat = if self.repeat.is_some() { None } else { Some(Instant::now()) };
            }
            ui.add(egui::DragValue::new(&mut self.s.repeat_ms).range(1..=60_000).suffix(" ms"));
            if ui.button(t.add_line).clicked() {
                let mut l = self.s.tx_lines.last().cloned().unwrap_or_default();
                if let Some(c) = self.sel() {
                    l.ch = c.cfg.alias.clone();
                }
                self.s.tx_lines.push(l);
            }
        });
        let aliases: Vec<String> = self.channels.iter().map(|c| c.cfg.alias.clone()).collect();
        let mut del = None;
        egui::ScrollArea::vertical().id_salt("txs").auto_shrink(false).show(ui, |ui| {
            egui::Grid::new("txgrid").striped(true).num_columns(9).show(ui, |ui| {
                for h in [t.h_sel, t.h_ch, t.h_id_hex, "Ext", "FD", "BRS", "DLC", t.h_data_hex, ""] {
                    theme::head(ui, h);
                }
                ui.end_row();
                for (i, l) in self.s.tx_lines.iter_mut().enumerate() {
                    tx_row(ui, i, l, &aliases);
                    if ui.small_button("x").clicked() {
                        del = Some(i);
                    }
                    ui.end_row();
                }
            });
        });
        if let Some(i) = del {
            self.s.tx_lines.remove(i);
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
            for c in &self.channels {
                let (on, st, t) = c.status();
                theme::dot(ui, on, t);
                ui.label(&c.cfg.alias);
                ui.label(theme::text(ui, st, t));
                theme::sep(ui);
            }
            let (rx, tx, paused) = {
                let r = self.rec.lock();
                (r.msgs.rx_count(), r.msgs.tx_count(), r.paused)
            };
            ui.label(format!("RX {rx}  TX {tx}"));
            if paused {
                theme::sep(ui);
                ui.label(theme::text(ui, "PAUSED", Tone::Warn));
            }
            if self.repeat.is_some() {
                theme::sep(ui);
                ui.label(theme::text(ui, format!("REPEAT {} ms", self.s.repeat_ms), Tone::Info));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let ctx = ui.ctx().clone();
                let hint = (t.key_hints)(
                    &ctx.format_shortcut(&KEY_PAUSE),
                    &ctx.format_shortcut(&KEY_SEND),
                    &ctx.format_shortcut(&KEY_SCAN),
                );
                ui.label(theme::text(ui, hint, Tone::Dim));
            });
        });
    }

    fn log_panel(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        theme::section(ui, t.s_log);
        ui.horizontal(|ui| {
            if ui.button(t.clear).clicked() {
                self.log.clear();
            }
        });
        egui::ScrollArea::vertical().id_salt("logs").stick_to_bottom(true).auto_shrink(false).show(ui, |ui| {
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

fn rate_combo(ui: &mut egui::Ui, id: &str, v: &mut u8, nominal: bool) {
    egui::ComboBox::from_id_salt(id).selected_text(Bitrate::ALL[(*v as usize).min(7)].label()).show_ui(ui, |ui| {
        for b in Bitrate::ALL.iter().filter(|b| !nominal || b.nominal_ok()) {
            ui.selectable_value(v, *b as u8, b.label());
        }
    });
}

fn tx_row(ui: &mut egui::Ui, i: usize, l: &mut TxLine, aliases: &[String]) {
    ui.checkbox(&mut l.selected, "");
    let known = aliases.contains(&l.ch);
    let ch_text = if known { RichText::new(&l.ch) } else { RichText::new(&l.ch).color(ui.visuals().error_fg_color) };
    egui::ComboBox::from_id_salt(("ch", i)).width(70.0).selected_text(ch_text).show_ui(ui, |ui| {
        for a in aliases {
            ui.selectable_value(&mut l.ch, a.clone(), a);
        }
    });
    ui.add_sized([90.0, ui.spacing().interact_size.y], egui::TextEdit::singleline(&mut l.id_hex));
    ui.checkbox(&mut l.ext, "");
    ui.checkbox(&mut l.fd, "");
    ui.add_enabled(l.fd, egui::Checkbox::new(&mut l.brs, ""));
    let max_dlc = if l.fd { 15 } else { 8 };
    l.dlc = l.dlc.min(max_dlc);
    egui::ComboBox::from_id_salt(("dlc", i)).width(48.0).selected_text(dlc_to_len(l.dlc).to_string()).show_ui(
        ui,
        |ui| {
            for d in 0..=max_dlc {
                ui.selectable_value(&mut l.dlc, d, dlc_to_len(d).to_string());
            }
        },
    );
    let ok = l.to_frame().is_ok();
    let mut te = egui::TextEdit::singleline(&mut l.data_hex);
    if !ok {
        te = te.text_color(ui.visuals().error_fg_color);
    }
    let h = ui.spacing().interact_size.y;
    ui.add_sized([420.0, h], te);
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let want = (self.s.theme.clone(), self.s.font_px);
        if want != self.theme_applied {
            theme::apply(ctx, &theme::by_name(&self.s.theme), self.s.font_px);
            self.theme_applied = want;
        }
        self.drain_events();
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
            self.send_selected(true);
        }
        if let Some(next) = self.repeat {
            if !self.any_open() {
                self.repeat = None;
                self.logln(Lvl::Warn, "repeat stopped: no open channel");
            } else {
                let now = Instant::now();
                if now >= next {
                    self.send_selected(false);
                    self.repeat = Some(now + Duration::from_millis(self.s.repeat_ms.max(1) as u64));
                }
                ctx.request_repaint_after(Duration::from_millis(self.s.repeat_ms.clamp(1, 50) as u64));
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let frame = theme::panel_frame(ui);
        // 아래쪽 패널(로그 · 송신)이 커져도 가운데 기록 표가 눌려 사라지지 않게, 창 높이의 일정 비율까지만.
        let h = ui.available_height();
        let bar = theme::bar_frame(ui);
        egui::Panel::top("menu").frame(bar).show(ui, |ui| self.menu_bar(ui));
        egui::Panel::top("top").frame(frame).show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("status").frame(frame).show(ui, |ui| self.status_bar(ui));
        if self.s.show_log {
            egui::Panel::bottom("log")
                .frame(frame)
                .resizable(true)
                .default_size(140.0)
                .min_size(90.0)
                .max_size((h * 0.25).max(90.0))
                .show(ui, |ui| self.log_panel(ui));
        }
        // 내용이 패널보다 길면 스크롤한다. 스크롤이 없으면 패널을 줄였을 때 내용이 아래 패널 위로 넘쳐 그려진다.
        egui::Panel::left("left").frame(frame).resizable(true).default_size(300.0).min_size(240.0).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("left_scroll").auto_shrink(false).show(ui, |ui| self.left_panel(ui));
        });
        egui::Panel::bottom("tx")
            .frame(frame)
            .resizable(true)
            .default_size(200.0)
            .min_size(120.0)
            .max_size((h * 0.35).max(120.0))
            .show(ui, |ui| self.tx_list(ui));
        if self.show_ids {
            egui::Panel::right("ids")
                .frame(frame)
                .resizable(true)
                .default_size(180.0)
                .min_size(140.0)
                .show(ui, |ui| self.id_panel(ui));
        }
        let central = theme::central_frame(ui);
        egui::CentralPanel::default().frame(central).show(ui, |ui| self.msg_table(ui));
        self.about(&ui.ctx().clone());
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
    fn update(&mut self, msgs: &MsgLog, key: (Finder, u64), visible: impl Fn(&Frame) -> bool) {
        let first = msgs.first_seq();
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.seqs.clear();
            self.scanned = first;
        }
        while self.seqs.front().is_some_and(|&s| s < first) {
            self.seqs.pop_front();
        }
        for seq in self.scanned.max(first)..msgs.next_seq() {
            if msgs.get_seq(seq).is_some_and(|e| visible(&e.frame)) {
                self.seqs.push_back(seq);
            }
        }
        self.scanned = msgs.next_seq();
    }
}
