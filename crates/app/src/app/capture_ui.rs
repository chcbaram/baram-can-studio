//! 기록 필터 창 (Trace 메뉴 · TRACE 제목줄 · 상태 줄의 FILTER). 표의 한 줄이 규칙 하나 (켬 · 채널 · 남김/버림 · ID).
//! 고치는 대로 바로 건다. 틀린 줄은 ID 칸이 빨갛고 빼고 건다. 규칙 판정은 `baram_can_core::capfilter`.

use baram_can_core::capfilter::{rows_to_text, CapFilter, Row};
use baram_can_proto::can::{Frame, IdType};
use eframe::egui;

use super::App;
use crate::theme::{self, Tone};

/// 16진 ID 글: 표준은 3 자리, 확장은 8 자리 (확장은 4 자리 이상이어야 확장으로 읽는다).
fn id_text(ext: bool, id: u32) -> String {
    if ext {
        format!("{id:08X}")
    } else {
        format!("{id:03X}")
    }
}

impl App {
    /// 표의 켠 줄을 기록기에 건다 (전체 켬이고 맞는 줄이 있을 때만). 버린 수는 0 부터.
    pub(super) fn apply_capture_filter(&mut self) {
        let parsed = CapFilter::parse(&rows_to_text(&self.s.capture_rows)).unwrap_or_default();
        let mut r = self.rec.lock();
        r.filter = (self.s.capture_on && !parsed.is_empty()).then_some(parsed);
        r.dropped.clear();
    }

    /// 채널마다 버린 수 (이름, 수) — 걸려 있을 때만. TRACE 제목줄 · 상태 줄 · 창에.
    pub(super) fn capture_dropped(&self) -> Option<Vec<(String, u64)>> {
        let r = self.rec.lock();
        r.filter.as_ref()?;
        let mut v: Vec<(String, u64)> =
            r.dropped.iter().map(|(ch, n)| (r.names.get(ch).cloned().unwrap_or_else(|| ch.to_string()), *n)).collect();
        v.sort();
        Some(v)
    }

    /// 창을 연다: 열 때마다 가운데 위쪽에 (업데이트 창처럼).
    pub(super) fn open_capture_win(&mut self) {
        self.cap_place = !self.cap_win;
        self.cap_win = true;
    }

    /// 트레이스 줄 오른쪽 클릭: 이 ID 를 버림 / 이 ID 만 남김 줄로 더하고 켠다 (모든 채널).
    pub(super) fn capture_add_id(&mut self, f: &Frame, drop: bool) {
        let ids = id_text(f.id_type == IdType::Ext, f.id);
        self.s.capture_rows.push(Row { on: true, ch: String::new(), drop, ids });
        self.s.capture_on = true;
        self.apply_capture_filter();
    }

    pub(super) fn capture_dialog(&mut self, ctx: &egui::Context) {
        if !self.cap_win {
            return;
        }
        let t = self.t();
        let mut open = true;
        let mut changed = false;
        let dropped = self.capture_dropped();
        let channels: Vec<String> = self.channels.iter().map(|c| c.cfg.alias.clone()).collect();
        // 트레이스에 나온 ID (본 ID 에서 더하기): (확장, ID, DBC 이름)
        let seen: Vec<(bool, u32, Option<String>)> = {
            let r = self.rec.lock();
            let mut v: Vec<(bool, u32)> = r.stats.iter().map(|(k, _)| (k.ext, k.id)).collect();
            v.sort();
            v.dedup();
            v.into_iter().map(|(e, i)| (e, i, self.s.signals.find(e, i).map(|m| m.name.clone()))).collect()
        };
        let place = std::mem::take(&mut self.cap_place);
        theme::window_centered(ctx, t.cap_title, &mut open, [520.0, 300.0], place, [true, false], |ui| {
            ui.horizontal(|ui| {
                changed |= ui.checkbox(&mut self.s.capture_on, t.cap_on).changed();
                if let Some(d) = &dropped {
                    theme::sep(ui);
                    let list = if d.is_empty() {
                        "0".to_string()
                    } else {
                        d.iter().map(|(n, c)| format!("{n} {c}")).collect::<Vec<_>>().join(" · ")
                    };
                    ui.label(theme::text(ui, format!("{}: {list}", t.cap_dropped), Tone::Warn));
                }
            });
            ui.add_space(4.0);
            let mut remove = None;
            // 줄무늬는 쓰지 않는다: 줄이 몇 개뿐이면 첫 줄만 골라 둔 것처럼 보였다. 머리 줄만 옅은 바탕
            let head_slot = ui.painter().add(egui::Shape::Noop);
            let mut head_y = (0.0f32, 0.0f32);
            let grid = egui::Grid::new("cap_rows").num_columns(5).show(ui, |ui| {
                let r = ui.label("");
                theme::head(ui, t.cap_h_ch);
                theme::head(ui, t.cap_h_act);
                theme::head(ui, "ID");
                ui.label("");
                head_y = (r.rect.top(), r.rect.bottom());
                ui.end_row();
                for (i, row) in self.s.capture_rows.iter_mut().enumerate() {
                    changed |= ui.checkbox(&mut row.on, "").changed();
                    let shown = if row.ch.is_empty() { t.cap_all_ch.to_string() } else { row.ch.clone() };
                    egui::ComboBox::from_id_salt(("cap_ch", i)).width(90.0).selected_text(shown).show_ui(ui, |ui| {
                        changed |= ui.selectable_value(&mut row.ch, String::new(), t.cap_all_ch).changed();
                        for c in &channels {
                            changed |= ui.selectable_value(&mut row.ch, c.clone(), c).changed();
                        }
                    });
                    let act = if row.drop { t.cap_drop } else { t.cap_keep };
                    egui::ComboBox::from_id_salt(("cap_act", i)).width(70.0).selected_text(act).show_ui(ui, |ui| {
                        changed |= ui.selectable_value(&mut row.drop, false, t.cap_keep).changed();
                        changed |= ui.selectable_value(&mut row.drop, true, t.cap_drop).changed();
                    });
                    // ID 칸: 틀리면 빨갛게 (빈 칸은 아직 쓰는 중이라 그대로)
                    let bad = !row.ids.trim().is_empty() && !row.valid();
                    let mut edit = egui::TextEdit::singleline(&mut row.ids).hint_text(t.cap_id_hint);
                    if bad {
                        edit = edit.text_color(theme::tone(ui, Tone::Err));
                    }
                    // 표 칸 안에서는 desired_width 가 먹지 않아 크기를 정해 둔다 (확장 범위 17 자가 들어가게)
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    let w = ui.ctx().fonts_mut(|f| f.glyph_width(&font, '0')) * 18.0 + 12.0;
                    let r = ui.add_sized([w, ui.spacing().interact_size.y], edit);
                    changed |= r.changed();
                    if bad {
                        r.on_hover_text(t.cap_bad_id);
                    }
                    // ID 칸과 같은 높이의 정사각 단추
                    let h = ui.spacing().interact_size.y;
                    if ui.add_sized([h, h], egui::Button::new("×")).clicked() {
                        remove = Some(i);
                    }
                    ui.end_row();
                }
            });
            // 머리 줄 바탕: 표 폭 전체, 줄 사이 여백까지
            let pad = ui.spacing().item_spacing.y / 2.0;
            let g = grid.response.rect;
            let head = egui::Rect::from_min_max(
                egui::pos2(g.left() - 4.0, head_y.0 - pad),
                egui::pos2(g.right() + 4.0, head_y.1 + pad),
            );
            theme::table_head_bg(ui, head_slot, head);
            if let Some(i) = remove {
                self.s.capture_rows.remove(i);
                changed = true;
            }
            ui.horizontal(|ui| {
                if ui.button(t.cap_add_row).clicked() {
                    self.s.capture_rows.push(Row::default());
                }
                // 본 ID 에서 더하기: 고르면 그 ID 를 남김 줄로 (동작은 표에서 바꾼다)
                ui.add_enabled_ui(!seen.is_empty(), |ui| {
                    ui.menu_button(t.cap_add_seen, |ui| {
                        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                            for (ext, id, name) in &seen {
                                let label = match name {
                                    Some(n) => format!("{}  {n}", id_text(*ext, *id)),
                                    None => id_text(*ext, *id),
                                };
                                if ui.button(label).clicked() {
                                    self.s.capture_rows.push(Row { ids: id_text(*ext, *id), ..Default::default() });
                                    changed = true;
                                    ui.close();
                                }
                            }
                        });
                    })
                    .response
                    .on_hover_text(t.cap_add_seen_tip);
                });
            });
            ui.add_space(4.0);
            theme::inset(ui, |ui| ui.label(theme::text(ui, t.cap_help, Tone::Dim)));
        });
        self.cap_win = open;
        if changed {
            self.apply_capture_filter();
        }
    }
}
