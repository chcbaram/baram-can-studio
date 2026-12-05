//! 신호 해석 화면: 신호 편집기(DBC 편집), 신호 창(지금 값), DBC 불러오기 · 저장, 신호 값 CSV.
//!
//! 신호 정의는 설정(`Settings::signals`)에 저장된다. DBC 를 불러오면 같은 ID 메시지를 바꾸며 합친다.

use std::collections::HashMap;

use baram_can_core::dbc;
use baram_can_core::signal::{fmt_phys, ByteOrder, Message, Signal, Value};
use baram_can_proto::can::Frame;
use eframe::egui::{self, RichText};

use super::{App, Lvl};
use crate::theme::{self, Tone};
use baram_can_core::log::Dir;
use baram_can_core::stats::Key;

/// 예제 DBC: 가상 장치의 가짜 ECU 와 같은 배치.
pub const EXAMPLE_DBC: &str = include_str!("../../../../examples/virtual-ecu.dbc");

/// 편집기 상태 (저장하지 않음).
#[derive(Default)]
pub struct Editor {
    pub open: bool,
    /// 고른 메시지 (`signals.messages` 번호).
    pub sel: usize,
    /// 값 이름표 입력 칸 ("0=STOP, 1=RUN"). (메시지 번호, 신호 번호) → 글자.
    vals: HashMap<(usize, usize), String>,
}

/// 신호 값 한 줄: "speed = 123.4 rpm" (이름표가 있으면 "state = 1 RUN").
pub fn value_text(v: &Value) -> String {
    format!("{:<14} = {}", v.signal.name, value_only(v))
}

/// 값만: "123.4 rpm", "1 RUN".
pub fn value_only(v: &Value) -> String {
    let s = v.signal;
    let mut t = fmt_phys(s, v.phys);
    if let Some(l) = v.label() {
        t.push(' ');
        t.push_str(l);
    }
    if !s.unit.is_empty() {
        t.push(' ');
        t.push_str(&s.unit);
    }
    t
}

fn parse_values(s: &str) -> Option<Vec<(i64, String)>> {
    s.split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (v, n) = p.split_once('=')?;
            Some((v.trim().parse().ok()?, n.trim().to_string()))
        })
        .collect()
}

fn values_text(v: &[(i64, String)]) -> String {
    v.iter().map(|(k, n)| format!("{k}={n}")).collect::<Vec<_>>().join(", ")
}

/// 별도 그래프 창의 viewport.
pub(super) fn graph_viewport() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("graph_window")
}

impl App {
    pub(super) fn load_dbc(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("DBC", &["dbc"]).pick_file() else { return };
        match std::fs::read_to_string(&path) {
            Ok(text) => self.merge_dbc(&text, &path.display().to_string()),
            Err(e) => self.logln(Lvl::Err, format!("open {}: {e}", path.display())),
        }
    }

    pub(super) fn merge_dbc(&mut self, text: &str, from: &str) {
        let (db, bad) = dbc::parse(text);
        let (m, n) = (db.messages.len(), db.signal_count());
        self.s.signals.merge(db);
        self.editor.vals.clear();
        // 불러온 것이 바로 보이게 신호 창을 켠다 (꺼져 있으면 로그 한 줄 말고는 아무 변화가 없었다)
        self.s.show_signals = true;
        self.logln(Lvl::Ok, format!("signals: {m} messages, {n} signals from {from}"));
        if !bad.is_empty() {
            self.logln(Lvl::Warn, format!("signals: could not read lines {bad:?}"));
        }
    }

    pub(super) fn save_dbc(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("DBC", &["dbc"]).set_file_name("signals.dbc").save_file()
        else {
            return;
        };
        match std::fs::write(&path, dbc::write(&self.s.signals)) {
            Ok(()) => self.logln(Lvl::Ok, format!("saved signals to {}", path.display())),
            Err(e) => self.logln(Lvl::Err, format!("save {}: {e}", path.display())),
        }
    }

    /// 기록 전체의 신호 값을 CSV 로 (한 줄 = 신호 하나): Time,Ch,Message,Signal,Value,Unit,Raw
    pub(super) fn save_signal_values(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name("signals.csv").save_file()
        else {
            return;
        };
        let rows: Vec<(u64, u8, Frame)> =
            self.rec.lock().msgs.iter().filter(|e| e.dir.is_frame()).map(|e| (e.t_us, e.ch, e.frame)).collect();
        let t0 = rows.first().map_or(0, |r| r.0);
        let mut out = String::from("Time,Ch,Message,Signal,Value,Unit,Raw\n");
        let mut n = 0usize;
        for (t, ch, f) in &rows {
            let Some(m) = self.s.signals.for_frame(f) else { continue };
            let name = self.names.get(ch).map_or("?", String::as_str);
            for v in m.decode(f.payload()) {
                let us = t - t0;
                let value = v.label().map_or_else(|| fmt_phys(v.signal, v.phys), str::to_string);
                out.push_str(&format!(
                    "{}.{:06},{name},{},{},{value},{},{}\n",
                    us / 1_000_000,
                    us % 1_000_000,
                    m.name,
                    v.signal.name,
                    v.signal.unit,
                    v.raw
                ));
                n += 1;
            }
        }
        match std::fs::write(&path, out) {
            Ok(()) => self.logln(Lvl::Ok, format!("saved {n} signal values to {}", path.display())),
            Err(e) => self.logln(Lvl::Err, format!("save {}: {e}", path.display())),
        }
    }

    /// 편집기를 이 메시지로 연다. 정의가 없으면 받은 프레임으로 새로 만든다.
    pub(super) fn edit_message_for(&mut self, f: &Frame) {
        let ext = f.id_type == baram_can_proto::can::IdType::Ext;
        let i = match self.s.signals.messages.iter().position(|m| m.ext == ext && m.id == f.id) {
            Some(i) => i,
            None => {
                self.s.signals.messages.push(Message {
                    id: f.id,
                    ext,
                    name: format!("MSG_{:X}", f.id),
                    len: f.len,
                    signals: Vec::new(),
                });
                self.s.signals.messages.len() - 1
            }
        };
        self.editor.sel = i;
        self.editor.open = true;
    }

    /// 신호 창: 정의된 메시지 중 받은 것의 지금 값 (채널 · 방향마다).
    pub(super) fn signal_panel(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        if theme::section_closable(ui, t.s_signals, t.hide_panel_tip) {
            self.s.show_signals = false;
        }
        if self.s.signals.is_empty() {
            theme::inset(ui, |ui| ui.weak(t.no_signals));
            ui.horizontal(|ui| {
                if ui.button(t.load_dbc).clicked() {
                    self.load_dbc();
                }
                if ui.button(t.load_example).clicked() {
                    self.merge_dbc(EXAMPLE_DBC, "example");
                }
            });
            return;
        }
        let latest: Vec<(String, Frame)> = {
            let r = self.rec.lock();
            r.stats
                .iter()
                .filter(|(_, st)| self.s.signals.for_frame(&st.frame).is_some())
                .map(|(k, st)| (self.names.get(&k.ch).cloned().unwrap_or_default(), st.frame))
                .collect()
        };
        let mut edit = None;
        let mut pin = None;
        let mut hover = None;
        // 가로로도 스크롤: 긴 줄이 패널 폭을 밀어 창 밖으로 나가지 않게
        egui::ScrollArea::both().id_salt("signals").auto_shrink(false).show(ui, |ui| {
            if latest.is_empty() {
                theme::inset(ui, |ui| ui.weak(t.no_frames));
            }
            for (ch, f) in &latest {
                let Some(m) = self.s.signals.for_frame(f) else { continue };
                let head = format!("{} {:X} · {ch}", m.name, m.id);
                let r = ui.label(theme::text(ui, head, Tone::Head));
                if r.interact(egui::Sense::click()).double_clicked() {
                    edit = Some(*f);
                }
                theme::inset(ui, |ui| {
                    for v in m.decode(f.payload()) {
                        // 누르면 그래프에 올리거나 뺀다. 올린 신호는 그래프 색 ●
                        let key =
                            super::graph::SigKey { ch: ch.clone(), ext: m.ext, id: m.id, sig: v.signal.name.clone() };
                        let slot = self.s.graph_keys.iter().position(|k| *k == key);
                        let mark = match slot {
                            Some(i) => RichText::new("● ").color(theme::series(ui, i)),
                            None => RichText::new("  "),
                        };
                        // 그래프에서 누른 신호면 줄을 선택색으로
                        let fill = if self.focus_plot.as_ref() == Some(&key) {
                            ui.visuals().selection.bg_fill
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        let r = egui::Frame::NONE
                            .fill(fill)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(mark);
                                    ui.label(RichText::new(value_text(&v)).monospace())
                                })
                                .inner
                            })
                            .inner
                            .interact(egui::Sense::click())
                            .on_hover_text(t.graph);
                        if r.hovered() {
                            hover = Some(super::graph::Highlight {
                                ch: key.ch.clone(),
                                ext: key.ext,
                                id: key.id,
                                sig: Some(key.sig.clone()),
                            });
                        }
                        if r.clicked() {
                            pin = Some(key);
                        }
                    }
                });
                ui.add_space(4.0);
            }
        });
        if let Some(f) = edit {
            self.edit_message_for(&f);
        }
        if hover.is_some() {
            self.hover_plot = hover;
        }
        if let Some(k) = pin {
            self.toggle_plot(k);
        }
    }

    /// 그래프에 올리거나 뺀다 (그래프 창도 켠다).
    pub(super) fn toggle_plot(&mut self, key: super::graph::SigKey) {
        match self.s.graph_keys.iter().position(|k| *k == key) {
            Some(i) => {
                self.s.graph_keys.remove(i);
            }
            None => {
                self.s.graph_keys.push(key);
                self.s.show_graph = true;
            }
        }
    }

    /// 메인 화면 ↔ 그래프: 그래프가 한 일을 설정에 반영하고, 그래프에 지금 상태를 넘긴다 (매 화면 · 패널을 그린 뒤).
    pub(super) fn sync_graph(&mut self) {
        let out = std::mem::take(&mut self.gv.lock().out);
        if let Some(k) = out.remove {
            if self.focus_plot.as_ref() == Some(&k) {
                self.focus_plot = None;
            }
            self.s.graph_keys.retain(|g| *g != k);
        }
        if out.remove_all {
            self.s.graph_keys.clear();
            self.focus_plot = None;
        }
        if let Some(w) = out.window {
            self.s.graph_window = w;
        }
        if out.toggle_detach {
            self.s.graph_detached = !self.s.graph_detached;
        }
        if out.hide {
            self.s.show_graph = false;
        }
        // 제목 줄을 누르면 TRACE · 신호 창에서 그 신호 줄을 강조 (다시 누르면 해제)
        if let Some(k) = out.clicked {
            if self.focus_plot.as_ref() == Some(&k) {
                self.focus_plot = None;
            } else {
                // By ID 에서 보이게 그 메시지를 펼친다
                if let Some(ch) = self.names.iter().find(|(_, n)| **n == k.ch).map(|(c, _)| *c) {
                    self.expanded.insert(Key { ext: k.ext, id: k.id, ch, dir: Dir::Rx });
                }
                self.focus_plot = Some(k);
                self.focus_scroll = true;
            }
        }
        // 리플레이를 재생하거나 끄는 중이면 커서를 따라간다 (멈춰 있으면 확대 · 이동)
        let following = self.replay.as_ref().is_some_and(|r| r.playing || r.scrubbing);
        let cursor_s = self.replay.as_ref().map(|r| r.cur_us as f64 / 1e6);
        let paused = self.paused() && !following;
        let t = self.t();
        let mut v = self.gv.lock();
        if v.keys != self.s.graph_keys {
            v.keys = self.s.graph_keys.clone();
        }
        if v.db != self.s.signals {
            v.db = self.s.signals.clone();
        }
        v.window_s = self.s.graph_window;
        v.paused = paused;
        v.show_paused = paused && cursor_s.is_none();
        v.cursor_s = cursor_s;
        v.t = t;
        v.detached = self.s.graph_detached;
        v.graph.focus = self.focus_plot.clone();
    }

    /// 별도 창으로 뗀 그래프 (OS 창 하나). 창을 닫거나 붙이기를 누르면 메인 화면으로 돌아온다.
    /// 자기 주기로 그린다 (deferred): 메인 화면을 기다리게 하지 않는다. 받는 중이면 30 번/초 다시 그린다.
    pub(super) fn graph_window(&mut self, ctx: &egui::Context) {
        if !(self.s.show_graph && self.s.graph_detached) {
            return;
        }
        let t = self.t();
        let builder = egui::ViewportBuilder::default()
            .with_title(t.graph_window_title)
            .with_inner_size([900.0, 520.0])
            .with_min_inner_size([420.0, 220.0]);
        let gv = self.gv.clone();
        ctx.show_viewport_deferred(graph_viewport(), builder, move |ui, _| {
            let ctx = ui.ctx().clone();
            let mut v = gv.lock();
            if ctx.input(|i| i.viewport().close_requested()) {
                v.out.toggle_detach = true;
            }
            let frame = theme::panel_frame(ui);
            egui::CentralPanel::default().frame(frame).show(ui, |ui| super::graph_view::panel(ui, &mut v));
            // 받는 중 · 리플레이 재생 중이면 계속 따라 그린다 (30 번/초)
            if !v.paused {
                ctx.request_repaint_after(std::time::Duration::from_millis(33));
            }
            // 한 일이 있으면 메인 화면이 가져가게 깨운다
            if !v.out.is_empty() {
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
        });
    }

    /// 그래프 창 (메인 화면에 붙었을 때).
    pub(super) fn graph_panel(&mut self, ui: &mut egui::Ui) {
        let gv = self.gv.clone();
        super::graph_view::panel(ui, &mut gv.lock());
        self.sync_graph();
    }

    /// 신호 편집기 창: 왼쪽 메시지 목록, 오른쪽 메시지 · 신호 표 · 비트 배치 · 최근 프레임 해석.
    pub(super) fn signal_editor(&mut self, ctx: &egui::Context) {
        let t = self.t();
        let mut open = self.editor.open;
        // 최근 프레임 (미리보기용): (ext, id) → 데이터
        let latest: HashMap<(bool, u32), Frame> = {
            let r = self.rec.lock();
            r.stats.iter().map(|(k, st)| ((k.ext, k.id), st.frame)).collect()
        };
        theme::window(ctx, t.signal_editor, &mut open, [960.0, 600.0], |ui| {
            let mut load = false;
            let mut save = false;
            // 왼쪽 목록과 오른쪽 편집 사이에 틈 (선택 막대 · 구역 제목이 나눔선에 붙지 않게)
            let left_frame = egui::Frame::NONE.inner_margin(egui::Margin { right: 12, ..Default::default() });
            egui::Panel::left("sig_msgs").resizable(true).default_size(230.0).frame(left_frame).show(ui, |ui| {
                theme::section(ui, t.messages);
                ui.horizontal(|ui| {
                    if ui.button(t.add_message).clicked() {
                        self.s.signals.messages.push(Message {
                            id: 0,
                            name: "NEW".into(),
                            len: 8,
                            ..Default::default()
                        });
                        self.editor.sel = self.s.signals.messages.len() - 1;
                    }
                    let can_rm = self.editor.sel < self.s.signals.messages.len();
                    if ui.add_enabled(can_rm, egui::Button::new(t.remove)).clicked() {
                        self.s.signals.messages.remove(self.editor.sel);
                        self.editor.sel = self.editor.sel.saturating_sub(1);
                        self.editor.vals.clear();
                    }
                });
                egui::ScrollArea::vertical().id_salt("sig_msg_list").show(ui, |ui| {
                    ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                        // ID 는 왼쪽 정렬, 폭은 가장 긴 ID 만큼 (이름이 한 줄로 맞게). 예전 8 칸 오른쪽 정렬은 앞이 비었다
                        let w = self.s.signals.messages.iter().map(|m| format!("{:X}", m.id).len()).max().unwrap_or(3);
                        for (i, m) in self.s.signals.messages.iter().enumerate() {
                            let label = format!("{:<w$X}  {} ({})", m.id, m.name, m.signals.len());
                            if ui.selectable_label(self.editor.sel == i, label).clicked() {
                                self.editor.sel = i;
                            }
                        }
                    });
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    load = ui.button(t.load_dbc).clicked();
                    save = ui.button(t.save_dbc).clicked();
                });
            });
            let right_frame = egui::Frame::NONE.inner_margin(egui::Margin { left: 12, ..Default::default() });
            right_frame.show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("sig_edit").show(ui, |ui| {
                    let i = self.editor.sel;
                    let Some(m) = self.s.signals.messages.get_mut(i) else {
                        ui.weak(t.no_signals);
                        return;
                    };
                    theme::section(ui, &format!("{} {}", t.message, m.name));
                    ui.horizontal(|ui| {
                        theme::field(ui, "ID");
                        ui.add(egui::DragValue::new(&mut m.id).hexadecimal(3, false, true).range(0..=0x1FFF_FFFF));
                        ui.checkbox(&mut m.ext, "Ext");
                        ui.label(theme::text(ui, t.name.to_uppercase(), Tone::Dim));
                        ui.add(egui::TextEdit::singleline(&mut m.name).desired_width(140.0));
                        ui.label(theme::text(ui, t.h_len.to_uppercase(), Tone::Dim));
                        ui.add(egui::DragValue::new(&mut m.len).range(0..=64));
                    });
                    ui.add_space(8.0);
                    editor_signals(ui, t, m, i, &mut self.editor.vals);
                    ui.add_space(8.0);
                    theme::section(ui, t.bit_layout);
                    bit_layout(ui, t, m);
                    ui.add_space(8.0);
                    theme::section(ui, t.preview);
                    match latest.get(&(m.ext, m.id)) {
                        Some(f) => theme::inset(ui, |ui| {
                            ui.label(RichText::new(baram_can_core::fmt::data_hex(f)).monospace());
                            for v in m.decode(f.payload()) {
                                ui.label(RichText::new(value_text(&v)).monospace());
                            }
                        }),
                        None => theme::inset(ui, |ui| {
                            ui.weak(t.no_frames);
                        }),
                    }
                })
            });
            if load {
                self.load_dbc();
            }
            if save {
                self.save_dbc();
            }
        });
        self.editor.open = open;
    }
}

/// 신호 표 (편집).
fn editor_signals(
    ui: &mut egui::Ui,
    t: &crate::i18n::Tr,
    m: &mut Message,
    mi: usize,
    vals: &mut HashMap<(usize, usize), String>,
) {
    ui.horizontal(|ui| {
        if ui.button(t.add_signal).clicked() {
            // 아직 안 쓴 첫 비트에서 8 비트
            let used: Vec<u16> = m.signals.iter().flat_map(|s| s.bits()).collect();
            let start = (0..(m.len.max(1) as u16 * 8)).find(|b| !used.contains(b)).unwrap_or(0);
            m.signals.push(Signal {
                name: format!("sig{}", m.signals.len() + 1),
                start,
                len: 8,
                factor: 1.0,
                ..Default::default()
            });
        }
    });
    let mut del = None;
    // 첫 칸(색 표시)은 내용만큼 (기본 최소 칸 폭이면 이름 칸까지 크게 벌어졌다)
    egui::Grid::new(("sig_grid", mi)).striped(true).num_columns(11).min_col_width(0.0).show(ui, |ui| {
        for h in
            ["", t.name, t.h_start, t.h_len, t.h_order, t.h_signed, t.h_factor, t.h_offset, t.h_unit, t.h_values, ""]
        {
            theme::head(ui, h);
        }
        ui.end_row();
        for (si, s) in m.signals.iter_mut().enumerate() {
            // 비트 배치도와 같은 색 표시
            theme::inset(ui, |ui| ui.label(RichText::new("■").color(theme::series(ui, si))));
            // 표 안에서는 desired_width 가 무시돼서 크기를 정해 넣는다
            let h = ui.spacing().interact_size.y;
            ui.add_sized([130.0, h], egui::TextEdit::singleline(&mut s.name));
            ui.add(egui::DragValue::new(&mut s.start).range(0..=511));
            ui.add(egui::DragValue::new(&mut s.len).range(1..=64));
            egui::ComboBox::from_id_salt(("ord", mi, si))
                .width(90.0)
                .selected_text(if s.order == ByteOrder::Intel { "Intel" } else { "Motorola" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.order, ByteOrder::Intel, "Intel (LE)");
                    ui.selectable_value(&mut s.order, ByteOrder::Motorola, "Motorola (BE)");
                });
            ui.checkbox(&mut s.signed, "");
            ui.add(egui::DragValue::new(&mut s.factor).speed(0.01).max_decimals(6));
            ui.add(egui::DragValue::new(&mut s.offset).speed(0.1).max_decimals(6));
            ui.add_sized([60.0, h], egui::TextEdit::singleline(&mut s.unit));
            let buf = vals.entry((mi, si)).or_insert_with(|| values_text(&s.values));
            let ok = parse_values(buf);
            let mut te = egui::TextEdit::singleline(buf).hint_text("0=STOP, 1=RUN");
            if ok.is_none() {
                te = te.text_color(theme::tone(ui, Tone::Err));
            }
            if ui.add_sized([190.0, h], te).changed() {
                if let Some(v) = parse_values(buf) {
                    s.values = v;
                }
            }
            if ui.small_button("x").clicked() {
                del = Some(si);
            }
            ui.end_row();
        }
    });
    if let Some(si) = del {
        m.signals.remove(si);
        vals.retain(|(a, _), _| *a != mi);
    }
}

/// 비트 배치도: 바이트마다 한 줄, 비트 7 → 0. 신호마다 색, 겹치면 빨강.
fn bit_layout(ui: &mut egui::Ui, t: &crate::i18n::Tr, m: &Message) {
    let bytes = (m.len.max(1) as usize).min(64);
    let mut owner: Vec<Vec<usize>> = vec![Vec::new(); bytes * 8];
    for (si, s) in m.signals.iter().enumerate() {
        for b in s.bits() {
            if let Some(o) = owner.get_mut(b as usize) {
                o.push(si);
            }
        }
    }
    let font = egui::TextStyle::Small.resolve(ui.style());
    let cell = egui::vec2(34.0, 20.0);
    let err = theme::tone(ui, Tone::Err);
    let dim = theme::tone(ui, Tone::Dim);
    let line = ui.visuals().widgets.noninteractive.bg_stroke;
    let mut overlap = false;
    theme::inset(ui, |ui| {
        for byte in 0..bytes {
            ui.horizontal(|ui| {
                ui.label(theme::text(ui, format!("{byte:>2}"), Tone::Dim));
                for k in (0..8).rev() {
                    let b = byte * 8 + k;
                    let (rect, _) = ui.allocate_exact_size(cell, egui::Sense::hover());
                    let o = &owner[b];
                    let fill = match o.len() {
                        0 => None,
                        1 => Some(theme::series(ui, o[0]).gamma_multiply(0.55)),
                        _ => {
                            overlap = true;
                            Some(err)
                        }
                    };
                    if let Some(c) = fill {
                        ui.painter().rect_filled(rect.shrink(1.0), 0.0, c);
                    }
                    ui.painter().rect_stroke(rect, 0.0, line, egui::StrokeKind::Inside);
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, b.to_string(), font.clone(), dim);
                }
            });
        }
        if overlap {
            ui.label(theme::text(ui, t.overlap, Tone::Err));
        }
    });
}
