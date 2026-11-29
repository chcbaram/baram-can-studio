//! 화면. 배치는 원본 fdcan-gui 의 CAN 탭을 따른다.
//!
//! ```text
//! ┌ 메뉴: File · Device · View · Help ─────────────────────────────────┐
//! ├ 상단: 장치 선택 · Scan · Connect ──────────────────────────────────┤
//! │ 왼쪽: 장치 정보      │ 가운데 위: 수신/송신 기록 표 (가상 스크롤)   │
//! │       CAN 열기 설정  │ 가운데 아래: 송신 목록 (Send · Repeat)       │
//! │       필터           │                                             │
//! ├ 아래: 로그 ─────────────────────────────────────────────────────────┤
//! └ 상태 줄: 연결 · CAN 상태 · RX/TX 수 ───────────────────────────────┘
//! ```

use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use baram_can_core::fmt;
use baram_can_core::log::{Dir, MsgLog};
use baram_can_core::txlist::TxLine;
use baram_can_proto::boot::VersionResp;
use baram_can_proto::can::{dlc_to_len, Bitrate, FilterType, IdType};
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};

use crate::backend::{self, Caps, Event, Job, Target};
use crate::settings::{Settings, KEY};
use crate::theme;

const MODES: [&str; 3] = ["NORMAL", "MONITOR", "LOOPBACK"];

pub struct App {
    s: Settings,
    jobs: Sender<Job>,
    events: Receiver<Event>,
    targets: Vec<Target>,
    sel_target: usize,
    connected: Option<(Target, Caps)>,
    version: Option<Box<VersionResp>>,
    can_open: bool,
    log: Vec<String>,
    msgs: MsgLog,
    t0: Instant,
    repeat: Option<Instant>,
    theme_applied: (String, f32),
    show_about: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let s: Settings = cc.storage.and_then(|st| eframe::get_value(st, KEY)).unwrap_or_default();
        theme::install_fonts(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let (jobs, events) = backend::spawn_worker(move || ctx.request_repaint());
        let mut app = Self {
            msgs: MsgLog::new(s.rx_max),
            s,
            jobs,
            events,
            targets: Vec::new(),
            sel_target: 0,
            connected: None,
            version: None,
            can_open: false,
            log: Vec::new(),
            t0: Instant::now(),
            repeat: None,
            theme_applied: (String::new(), 0.0),
            show_about: false,
        };
        app.scan();
        app
    }

    fn now_ms(&self) -> u64 {
        self.t0.elapsed().as_millis() as u64
    }

    fn logln(&mut self, s: impl Into<String>) {
        let t = fmt::time_ms(self.now_ms());
        self.log.push(format!("[{t}] {}", s.into()));
        if self.log.len() > 2000 {
            self.log.drain(..500);
        }
    }

    fn scan(&mut self) {
        self.targets = backend::scan(self.s.only_fdcan);
        self.sel_target = self.targets.iter().position(|t| t.name == self.s.last_port).unwrap_or(0);
        let n = self.targets.len();
        self.logln(format!("scan: {n} device(s)"));
    }

    fn job(&mut self, j: Job) {
        let _ = self.jobs.send(j);
    }

    fn drain_events(&mut self) {
        while let Ok(ev) = self.events.try_recv() {
            match ev {
                Event::Log(s) => self.logln(s),
                Event::DeviceLog(s) => self.logln(format!("dev: {}", s.trim_end())),
                Event::Connected { target, caps, version } => {
                    self.logln(format!("connected: {} ({})", target.name, target.kind.label()));
                    self.s.last_port = target.name.clone();
                    self.connected = Some((target, caps));
                    self.version = version;
                }
                Event::Disconnected => {
                    self.logln("disconnected");
                    self.connected = None;
                    self.version = None;
                    self.can_open = false;
                    self.repeat = None;
                }
                Event::CanOpened(o) => self.can_open = o,
                Event::CanFilter(f) => {
                    self.s.filter_range = f.ftype == FilterType::Range;
                    self.s.filter_ext = f.id_type == IdType::Ext;
                    self.s.filter_id1 = format!("{:X}", f.id1);
                    self.s.filter_id2 = format!("{:X}", f.id2);
                }
                Event::CanRx(f) => {
                    let t = self.now_ms();
                    self.msgs.push(t, Dir::Rx, f);
                }
            }
        }
    }

    fn send_selected(&mut self) {
        let mut out = Vec::new();
        let mut errs = Vec::new();
        for (i, l) in self.s.tx_lines.iter().enumerate().filter(|(_, l)| l.selected) {
            match l.to_frame() {
                Ok(f) => out.push(f),
                Err(e) => errs.push(format!("tx line {}: {e:?}", i + 1)),
            }
        }
        for e in errs {
            self.logln(e);
        }
        for f in out {
            let t = self.now_ms();
            self.msgs.push(t, Dir::Tx, f);
            self.job(Job::CanSend(f));
        }
    }

    // ── 화면 조각 ─────────────────────────────────────────────

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let is_conn = self.connected.is_some();
            ui.add_enabled_ui(!is_conn, |ui| {
                let label = self
                    .targets
                    .get(self.sel_target)
                    .map(|t| format!("{} [{}]", t.name, t.kind.label()))
                    .unwrap_or_else(|| "(no device)".into());
                egui::ComboBox::from_id_salt("dev").width(320.0).selected_text(label).show_ui(ui, |ui| {
                    for (i, t) in self.targets.iter().enumerate() {
                        ui.selectable_value(&mut self.sel_target, i, format!("{} [{}]", t.name, t.kind.label()))
                            .on_hover_text(&t.desc);
                    }
                });
                if ui.button("Scan").clicked() {
                    self.scan();
                }
                ui.checkbox(&mut self.s.only_fdcan, "FDCAN only");
            });
            if is_conn {
                if ui.button("Disconnect").clicked() {
                    self.job(Job::Disconnect);
                }
            } else if ui.add_enabled(!self.targets.is_empty(), egui::Button::new("Connect")).clicked() {
                let t = self.targets[self.sel_target].clone();
                self.job(Job::Connect(t));
            }
        });
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let config = egui::containers::menu::MenuConfig::new().style(theme::menu_style);
        egui::MenuBar::new().style(theme::menu_bar_style).config(config).ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("Clear messages").clicked() {
                    self.msgs.clear();
                }
                if ui.button("Clear log").clicked() {
                    self.log.clear();
                }
                ui.separator();
                if ui.button("Quit").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Device", |ui| {
                let is_conn = self.connected.is_some();
                if ui.add_enabled(!is_conn, egui::Button::new("Scan")).clicked() {
                    self.scan();
                }
                ui.add_enabled(!is_conn, egui::Checkbox::new(&mut self.s.only_fdcan, "FDCAN only"));
                ui.separator();
                if is_conn {
                    if ui.button("Disconnect").clicked() {
                        self.job(Job::Disconnect);
                    }
                } else if ui.add_enabled(!self.targets.is_empty(), egui::Button::new("Connect")).clicked() {
                    let t = self.targets[self.sel_target].clone();
                    self.job(Job::Connect(t));
                }
                let led = self.connected.as_ref().is_some_and(|(_, c)| c.led);
                if ui.add_enabled(led, egui::Button::new("Blink LED")).clicked() {
                    self.job(Job::Led);
                }
            });
            ui.menu_button("View", |ui| {
                ui.menu_button("Theme", |ui| {
                    for p in theme::ALL {
                        ui.radio_value(&mut self.s.theme, p.name.to_string(), p.name);
                    }
                });
                ui.menu_button("Font size", |ui| {
                    for px in theme::FONT_SIZES {
                        ui.radio_value(&mut self.s.font_px, px, format!("{px} px"));
                    }
                });
                ui.separator();
                ui.checkbox(&mut self.s.auto_scroll, "Auto scroll");
            });
            ui.menu_button("Help", |ui| {
                if ui.button("About").clicked() {
                    self.show_about = true;
                }
            });
        });
    }

    fn about(&mut self, ctx: &egui::Context) {
        egui::Window::new("About")
            .open(&mut self.show_about)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.heading("baram-can-studio");
                ui.label(format!("version {}", env!("CARGO_PKG_VERSION")));
                ui.label("CAN-FD bus analyzer");
                ui.hyperlink(env!("CARGO_PKG_REPOSITORY"));
                ui.weak("Font: BaramCanMono, based on D2Coding (SIL OFL 1.1)");
            });
    }

    fn left_panel(&mut self, ui: &mut egui::Ui) {
        let caps = self.connected.as_ref().map(|(_, c)| *c).unwrap_or_default();
        theme::section(ui, "Device");
        match (&self.connected, &self.version) {
            (Some((t, _)), Some(v)) => {
                ui.label(&t.name);
                ui.label(format!("boot {} {}", v.boot.name_str(), v.boot.version_str()));
                ui.label(format!("firm {} {}", v.firm.name_str(), v.firm.version_str()));
            }
            (Some((t, _)), None) => {
                ui.label(&t.name);
            }
            _ => {
                ui.weak("not connected");
            }
        }
        if caps.led && ui.button("LED").clicked() {
            self.job(Job::Led);
        }
        ui.add_space(12.0);
        theme::section(ui, "CAN");
        let editable = self.connected.is_some() && !self.can_open;
        ui.add_enabled_ui(editable, |ui| {
            egui::Grid::new("open").num_columns(2).show(ui, |ui| {
                if caps.modes || self.connected.is_none() {
                    ui.label("Mode");
                    egui::ComboBox::from_id_salt("mode").selected_text(MODES[self.s.mode as usize % 3]).show_ui(
                        ui,
                        |ui| {
                            for (i, m) in MODES.iter().enumerate() {
                                ui.selectable_value(&mut self.s.mode, i as u8, *m);
                            }
                        },
                    );
                    ui.end_row();
                }
                ui.label("Nominal");
                rate_combo(ui, "nom", &mut self.s.nominal, true);
                ui.end_row();
                ui.label("FD");
                ui.horizontal(|ui| {
                    ui.add_enabled(caps.fd || self.connected.is_none(), egui::Checkbox::new(&mut self.s.fd, "FD"));
                    ui.add_enabled(self.s.fd, egui::Checkbox::new(&mut self.s.brs, "BRS"));
                });
                ui.end_row();
                ui.label("Data");
                ui.add_enabled_ui(self.s.fd && self.s.brs, |ui| rate_combo(ui, "data", &mut self.s.data, false));
                ui.end_row();
            });
        });
        ui.horizontal(|ui| {
            if !self.can_open {
                if ui.add_enabled(self.connected.is_some(), egui::Button::new("Open")).clicked() {
                    let o = self.s.open_opt();
                    self.job(Job::CanOpen(o));
                }
            } else if ui.button("Close").clicked() {
                self.job(Job::CanClose);
                self.repeat = None;
            }
            let (txt, col) = if self.can_open {
                ("OPEN", ui.visuals().strong_text_color())
            } else {
                ("CLOSED", ui.visuals().weak_text_color())
            };
            ui.label(RichText::new(txt).color(col));
        });
        if caps.hw_filter || self.connected.is_none() {
            ui.add_space(12.0);
            theme::section(ui, "Filter");
            ui.add_enabled_ui(self.can_open, |ui| {
                egui::Grid::new("filter").num_columns(2).show(ui, |ui| {
                    ui.label("Type");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.s.filter_range, false, "MASK");
                        ui.radio_value(&mut self.s.filter_range, true, "RANGE");
                    });
                    ui.end_row();
                    ui.label("ID");
                    ui.checkbox(&mut self.s.filter_ext, "Ext");
                    ui.end_row();
                    ui.label(if self.s.filter_range { "From" } else { "ID" });
                    ui.text_edit_singleline(&mut self.s.filter_id1);
                    ui.end_row();
                    ui.label(if self.s.filter_range { "To" } else { "Mask" });
                    ui.text_edit_singleline(&mut self.s.filter_id2);
                    ui.end_row();
                });
                ui.horizontal(|ui| {
                    if ui.button("Set").clicked() {
                        match self.s.filter() {
                            Some(f) => self.job(Job::CanSetFilter(f)),
                            None => self.logln("filter: bad hex"),
                        }
                    }
                    if ui.button("Get").clicked() {
                        self.job(Job::CanGetFilter);
                    }
                });
            });
        }
    }

    fn msg_table(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, "Messages");
        ui.horizontal(|ui| {
            if ui.button("Clear").clicked() {
                self.msgs.clear();
            }
            ui.checkbox(&mut self.s.auto_scroll, "Auto scroll");
            ui.weak(format!("{} / {} rows", self.msgs.len(), self.msgs.capacity()));
        });
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace) + 2.0;
        let rx_col = ui.visuals().text_color();
        let tx_col = ui.visuals().widgets.hovered.fg_stroke.color;
        TableBuilder::new(ui)
            .id_salt("msgs")
            .striped(true)
            .stick_to_bottom(self.s.auto_scroll)
            .column(Column::exact(90.0))
            .column(Column::exact(80.0))
            .column(Column::exact(40.0))
            .column(Column::exact(100.0))
            .column(Column::exact(36.0))
            .column(Column::remainder())
            .header(row_h, |mut h| {
                for t in ["Time", "ID", "Dir", "Type", "Len", "Data"] {
                    h.col(|ui| {
                        ui.strong(t);
                    });
                }
            })
            .body(|body| {
                body.rows(row_h, self.msgs.len(), |mut row| {
                    let Some(e) = self.msgs.get(row.index()) else { return };
                    let col = if e.dir == Dir::Tx { tx_col } else { rx_col };
                    let cells = [
                        fmt::time_ms(e.t_ms),
                        fmt::id(&e.frame),
                        if e.dir == Dir::Tx { "TX".into() } else { "RX".into() },
                        fmt::kind(&e.frame).into(),
                        e.frame.len.to_string(),
                        fmt::data_hex(&e.frame),
                    ];
                    for c in cells {
                        row.col(|ui| {
                            ui.label(RichText::new(c).color(col));
                        });
                    }
                });
            });
    }

    fn tx_list(&mut self, ui: &mut egui::Ui) {
        let can_send = self.can_open;
        theme::section(ui, "Send");
        ui.horizontal(|ui| {
            if ui.add_enabled(can_send, egui::Button::new("Send")).clicked() {
                self.send_selected();
            }
            let rep = if self.repeat.is_some() { "Stop" } else { "Repeat" };
            if ui.add_enabled(can_send, egui::Button::new(rep)).clicked() {
                self.repeat = if self.repeat.is_some() { None } else { Some(Instant::now()) };
            }
            ui.add(egui::DragValue::new(&mut self.s.repeat_ms).range(1..=60_000).suffix(" ms"));
            if ui.button("+ Line").clicked() {
                let l = self.s.tx_lines.last().cloned().unwrap_or_default();
                self.s.tx_lines.push(l);
            }
        });
        let mut del = None;
        egui::ScrollArea::vertical().id_salt("txs").show(ui, |ui| {
            egui::Grid::new("txgrid").striped(true).num_columns(8).show(ui, |ui| {
                for h in ["Sel", "ID (hex)", "Ext", "FD", "BRS", "DLC", "Data (hex)", ""] {
                    ui.strong(h);
                }
                ui.end_row();
                for (i, l) in self.s.tx_lines.iter_mut().enumerate() {
                    tx_row(ui, i, l);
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
        ui.horizontal(|ui| {
            match &self.connected {
                Some((t, _)) => ui.label(format!("{} [{}]", t.name, t.kind.label())),
                None => ui.weak("offline"),
            };
            ui.separator();
            ui.label(if self.can_open { "CAN OPEN" } else { "CAN CLOSED" });
            ui.separator();
            ui.label(format!("RX {}  TX {}", self.msgs.rx_count(), self.msgs.tx_count()));
            if self.repeat.is_some() {
                ui.separator();
                ui.label(format!("repeat {} ms", self.s.repeat_ms));
            }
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

fn tx_row(ui: &mut egui::Ui, i: usize, l: &mut TxLine) {
    ui.checkbox(&mut l.selected, "");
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
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let want = (self.s.theme.clone(), self.s.font_px);
        if want != self.theme_applied {
            let p = theme::ALL.iter().find(|p| p.name == self.s.theme).copied().unwrap_or(theme::MONO);
            theme::apply(ctx, &p, self.s.font_px);
            self.theme_applied = want;
        }
        self.drain_events();
        if let Some(next) = self.repeat {
            let now = Instant::now();
            if now >= next {
                self.send_selected();
                self.repeat = Some(now + Duration::from_millis(self.s.repeat_ms.max(1) as u64));
            }
            ctx.request_repaint_after(Duration::from_millis(self.s.repeat_ms.clamp(1, 50) as u64));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let frame = theme::panel_frame(ui.style());
        egui::Panel::top("menu").frame(frame).show(ui, |ui| self.menu_bar(ui));
        egui::Panel::top("top").frame(frame).show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("status").frame(frame).show(ui, |ui| self.status_bar(ui));
        egui::Panel::bottom("log").frame(frame).resizable(true).default_size(140.0).show(ui, |ui| {
            theme::section(ui, "Log");
            ui.horizontal(|ui| {
                if ui.button("Clear").clicked() {
                    self.log.clear();
                }
            });
            egui::ScrollArea::vertical().id_salt("logs").stick_to_bottom(true).auto_shrink(false).show(ui, |ui| {
                for l in &self.log {
                    ui.label(l);
                }
            });
        });
        egui::Panel::left("left").frame(frame).resizable(true).default_size(280.0).show(ui, |ui| self.left_panel(ui));
        egui::Panel::bottom("tx").frame(frame).resizable(true).default_size(200.0).show(ui, |ui| self.tx_list(ui));
        egui::CentralPanel::default().frame(frame).show(ui, |ui| self.msg_table(ui));
        self.about(&ui.ctx().clone());
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, KEY, &self.s);
    }
}
