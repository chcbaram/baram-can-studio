//! 송신 줄 편집 (U6-3): 목록에서 고른 줄의 바이트 칸 · 신호 값.
//!
//! 목록 줄은 요약(한 줄 데이터 글자)이고, 고른 줄은 송신 패널 오른쪽에서 자세히 고친다.
//! - 바이트 칸: 8 개씩 줄로 (FD 64 바이트면 8 줄). 칸을 누르고 16진 두 자리를 치면 다음 칸으로 (16진 편집기처럼).
//! - 신호 값: DBC 에 그 ID 가 있으면 신호마다 물리값(또는 값 이름표)을 고치고, 바이트에 바로 써 넣는다.
//!   멀티플렉서면 지금 고른 mux 값의 신호만.

use baram_can_core::signal::{fmt_phys, Db};
use baram_can_core::txlist::TxLine;
use eframe::egui::{self, RichText};

use crate::theme::{self, Tone};

/// 바이트 칸 편집 상태: (줄, 바이트 번호, 친 글자). 칸에 들어가면 비우고 시작해서 두 자리를 치면 바꾼다.
#[derive(Default)]
pub(super) struct TxEdit {
    cell: Option<(usize, usize, String)>,
    /// 마우스를 올린 칸 (줄, 바이트). 지난 화면 것 (번호 표시는 칸보다 먼저 그린다).
    hover: Option<(usize, usize)>,
    /// 목록의 데이터 글자 칸에서 커서가 있는 바이트 (줄, 번호). 바이트 칸에서도 그 칸을 강조한다.
    pub text: Option<(usize, usize)>,
    /// 바이트 칸을 그 위치로 스크롤한 마지막 `text` (같은 곳이면 다시 스크롤하지 않는다: 손으로 스크롤할 수 있게).
    scrolled: Option<(usize, usize)>,
    /// 송신 표 데이터 열 머리의 오프셋 눈금 자리 (바이트, 화면 x). 지난 화면 것.
    pub ruler: Vec<(usize, f32)>,
    /// 개발용 캡처: 바이트 칸에서 이 바이트를 가리키는 것처럼 (마우스 · 포커스를 흉내 낼 수 없어서).
    pub pin: Option<(usize, usize)>,
}

impl TxEdit {
    /// 바이트 칸에서 고치는(없으면 마우스를 올린) 바이트 (줄, 번호). 목록의 데이터 글자 칸이 그 자리를 표시한다.
    pub fn grid_mark(&self) -> Option<(usize, usize)> {
        self.cell.as_ref().map(|(l, k, _)| (*l, *k)).or(self.hover).or(self.pin)
    }
}

fn cell_id(line: usize, k: usize) -> egui::Id {
    egui::Id::unique(("tx_byte", line, k))
}

impl super::App {
    pub(super) fn tx_editor(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        let Some(i) = self.tx_cur.filter(|&i| i < self.s.tx_lines.len()) else { return };
        let (lines, db) = (&mut self.s.tx_lines, &self.s.signals);
        let l = &mut lines[i];
        let mut close = false;
        ui.horizontal(|ui| {
            ui.label(theme::text(ui, (t.tx_edit_title)(i + 1), Tone::Head));
            let id = format!("{} · {} B", l.id_hex.trim().to_uppercase(), l.len());
            ui.label(theme::text(ui, id, Tone::Dim));
            // 지금 고치는(없으면 마우스를 올린) 바이트의 번호 (16진 · 10진).
            // 칸이 스크롤돼 오프셋 줄 · 열 번호가 안 보여도 알 수 있게 위에 둔다
            let editing = self.tx_edit.cell.as_ref().filter(|(line, _, _)| *line == i).map(|(_, k, _)| *k);
            let hover = self.tx_edit.hover.filter(|(line, _)| *line == i).map(|(_, k)| k);
            let text = self.tx_edit.text.filter(|(line, _)| *line == i).map(|(_, k)| k);
            if let Some(k) = editing.or(text).or(hover) {
                theme::sep(ui);
                ui.label(theme::text(ui, format!("[0x{k:02X}] {k}"), Tone::Warn));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = ui.small_button("x").clicked();
            });
        });
        if close {
            self.tx_cur = None;
            return;
        }
        let Some(mut bytes) = l.bytes() else {
            ui.label(theme::text(ui, t.tx_bad_hex, Tone::Err));
            return;
        };
        let before = bytes.clone();
        egui::ScrollArea::vertical().id_salt("tx_edit_scroll").auto_shrink(false).show(ui, |ui| {
            ui.label(theme::text(ui, t.tx_bytes.to_uppercase(), Tone::Dim)).on_hover_text(t.tx_bytes_tip);
            byte_grid(ui, &mut self.tx_edit, i, &mut bytes);
            ui.add_space(8.0);
            signal_fields(ui, t, db, l, &mut bytes);
        });
        if bytes != before {
            l.set_bytes(&bytes);
        }
    }
}

/// 바이트 칸: 8 개씩 한 줄, 앞에 오프셋.
fn byte_grid(ui: &mut egui::Ui, st: &mut TxEdit, line: usize, bytes: &mut [u8]) {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let cw = ui.painter().layout_no_wrap("00".into(), font, egui::Color32::WHITE).size().x;
    let mut next_focus = None;
    st.hover = None;
    let cell_w = cw + 10.0;
    egui::Grid::new(("tx_bytes", line)).spacing([4.0, 4.0]).min_col_width(0.0).show(ui, |ui| {
        // 열 번호 (+0 ~ +7): 줄 앞 오프셋과 더하면 바이트 번호
        ui.label("");
        for c in 0..bytes.len().min(8) {
            let h = ui.text_style_height(&egui::TextStyle::Monospace);
            ui.add_sized([cell_w, h], egui::Label::new(theme::text(ui, format!("+{c}"), Tone::Dim)));
        }
        ui.end_row();
        for (row, chunk) in bytes.chunks_mut(8).enumerate() {
            ui.label(theme::text(ui, format!("{:>2}", row * 8), Tone::Dim));
            for (c, b) in chunk.iter_mut().enumerate() {
                let k = row * 8 + c;
                let editing = matches!(&st.cell, Some((l, j, _)) if *l == line && *j == k);
                let mut buf = match &st.cell {
                    Some((_, _, s)) if editing => s.clone(),
                    _ => format!("{b:02X}"),
                };
                let te = egui::TextEdit::singleline(&mut buf)
                    .id(cell_id(line, k))
                    .font(egui::TextStyle::Monospace)
                    .margin(egui::Margin::symmetric(2, 2))
                    .align(egui::Align2::CENTER_CENTER)
                    .char_limit(2)
                    .hint_text(format!("{b:02X}"));
                let resp = ui.add_sized([cell_w, ui.spacing().interact_size.y], te);
                if resp.hovered() {
                    st.hover = Some((line, k));
                }
                // 목록의 글자 칸 커서가 이 바이트에 있으면 테두리를 강조색으로
                if st.text == Some((line, k)) {
                    let c = theme::tone(ui, Tone::Warn);
                    ui.painter().rect_stroke(resp.rect, 0.0, egui::Stroke::new(2.0, c), egui::StrokeKind::Outside);
                    // 커서가 다른 바이트로 옮겨 갔을 때만 그 칸이 보이게 스크롤
                    if st.scrolled != st.text {
                        st.scrolled = st.text;
                        resp.scroll_to_me(Some(egui::Align::Center));
                    }
                }
                if resp.gained_focus() {
                    st.cell = Some((line, k, String::new()));
                    continue;
                }
                if !resp.has_focus() {
                    // 한 자리만 치고 나가면 그 값으로 (A → 0A)
                    if editing {
                        if let Some((_, _, s)) = st.cell.take() {
                            if let Ok(v) = u8::from_str_radix(&s, 16) {
                                *b = v;
                            }
                        }
                    }
                    continue;
                }
                if resp.changed() {
                    let s: String = buf.chars().filter(char::is_ascii_hexdigit).take(2).collect();
                    let s = s.to_uppercase();
                    if s.len() == 2 {
                        *b = u8::from_str_radix(&s, 16).unwrap_or(*b);
                        st.cell = None;
                        next_focus = Some(k + 1);
                    } else {
                        st.cell = Some((line, k, s));
                    }
                }
            }
            ui.end_row();
        }
    });
    if let Some(k) = next_focus {
        if k < bytes.len() {
            ui.memory_mut(|m| m.request_focus(cell_id(line, k)));
        } else {
            ui.memory_mut(|m| m.surrender_focus(cell_id(line, k - 1)));
        }
    }
}

/// 신호 값 칸. DBC 에 이 ID 가 없으면 안내만.
fn signal_fields(ui: &mut egui::Ui, t: &crate::i18n::Tr, db: &Db, l: &mut TxLine, bytes: &mut Vec<u8>) {
    let id = u32::from_str_radix(l.id_hex.trim().trim_start_matches("0x"), 16).ok();
    let Some(m) = id.and_then(|id| db.find(l.ext, id)) else {
        if !db.is_empty() {
            ui.label(theme::text(ui, t.tx_no_msg, Tone::Dim));
        }
        return;
    };
    ui.label(theme::text(ui, &m.name, Tone::Head));
    if (m.len as usize) > bytes.len() && ui.button((t.tx_msg_len)(m.len as usize)).clicked() {
        // DBC 길이가 더 길면 맞춘다 (FD 길이면 FD 로)
        if m.len > 8 {
            l.fd = true;
        }
        l.set_bytes(bytes);
        l.data_hex = l.data_hex.clone() + &" 00".repeat(m.len as usize - bytes.len());
        l.fit_dlc();
        l.fit_data();
        if let Some(b) = l.bytes() {
            *bytes = b;
        }
    }
    let vals: Vec<(usize, i64)> = m
        .decode(bytes)
        .iter()
        .map(|v| (m.signals.iter().position(|s| std::ptr::eq(s, v.signal)).unwrap_or(0), v.raw))
        .collect();
    let mut write: Option<(usize, i64)> = None;
    egui::Grid::new("tx_sigs").num_columns(3).show(ui, |ui| {
        for (si, raw) in vals {
            let s = &m.signals[si];
            let mux = if s.is_mux { " (M)".to_string() } else { s.mux.map(|v| format!(" (m{v})")).unwrap_or_default() };
            // 신호 이름은 DBC 그대로 (대문자로 바꾸지 않는다)
            ui.label(theme::text(ui, format!("{}{mux}", s.name), Tone::Dim));
            let (lo, hi) = s.raw_range();
            if s.values.is_empty() {
                let mut v = s.phys(raw);
                let (a, b) = (s.phys(lo), s.phys(hi));
                let (a, b) = if a <= b { (a, b) } else { (b, a) };
                let step = s.factor.abs().max(1e-9);
                let dv = egui::DragValue::new(&mut v)
                    .range(a..=b)
                    .speed(step)
                    .custom_formatter(|x, _| fmt_phys(s, x))
                    .custom_parser(|txt| txt.trim().parse().ok());
                if ui.add(dv).changed() {
                    write = Some((si, s.to_raw(v).clamp(lo, hi)));
                }
            } else {
                // 값 이름표가 있으면 고르기 (표에 없는 값이면 숫자로 보인다)
                let cur = s.values.iter().find(|(v, _)| *v == raw).map_or(raw.to_string(), |(v, n)| format!("{v} {n}"));
                let mut pick = raw;
                egui::ComboBox::from_id_salt(("tx_val", si)).selected_text(cur).show_ui(ui, |ui| {
                    for (v, n) in &s.values {
                        ui.selectable_value(&mut pick, *v, format!("{v} {n}"));
                    }
                });
                if pick != raw {
                    write = Some((si, pick.clamp(lo, hi)));
                }
            }
            ui.label(RichText::new(&s.unit).color(theme::tone(ui, Tone::Dim)));
            ui.end_row();
        }
    });
    if let Some((si, raw)) = write {
        m.signals[si].write(bytes, raw);
    }
}
