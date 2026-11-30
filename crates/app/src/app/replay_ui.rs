//! 리플레이 막대: 재생 · 속도 · 반복 · 진행바 (`crate::replay`).
//!
//! 진행바는 영상 편집기처럼 누르거나 끌면 그 시각으로 옮겨지고, 트레이스 · By ID · 신호 창 · 그래프가
//! 바로 그 시각의 모습이 된다. 밑그림은 시간대별 프레임 수 (어디에 트래픽이 몰렸는지).

use baram_can_core::fmt;
use eframe::egui::{self, pos2, vec2, Rect, RichText, Sense, Stroke};

use crate::replay::{Replay, SPEEDS};
use crate::theme::{self, Tone};

fn speed_label(s: f64) -> String {
    format!("×{s}")
}

impl super::App {
    /// 매 화면: 재생 중이면 커서를 옮기고, 화살표 · Home · End 로 옮긴다 (글자 입력 중이 아닐 때).
    pub(super) fn replay_logic(&mut self, ctx: &egui::Context) {
        let Some(rp) = self.replay.as_mut() else { return };
        let mut r = self.rec.lock();
        rp.tick(&mut r);
        if !ctx.egui_wants_keyboard_input() {
            use egui::{Key, Modifiers};
            let k = |m: Modifiers, key: Key| ctx.input_mut(|i| i.consume_key(m, key));
            let sec = 1_000_000u64;
            if k(Modifiers::SHIFT, Key::ArrowRight) {
                rp.seek(&mut r, rp.cur_us + sec);
            } else if k(Modifiers::SHIFT, Key::ArrowLeft) {
                rp.seek(&mut r, rp.cur_us.saturating_sub(sec));
            } else if k(Modifiers::NONE, Key::ArrowRight) {
                rp.step(&mut r, true);
            } else if k(Modifiers::NONE, Key::ArrowLeft) {
                rp.step(&mut r, false);
            } else if k(Modifiers::NONE, Key::Home) {
                rp.seek(&mut r, 0);
            } else if k(Modifiers::NONE, Key::End) {
                let end = rp.end_us();
                rp.seek(&mut r, end);
            }
        }
        if rp.playing {
            ctx.request_repaint();
        }
    }

    pub(super) fn replay_bar(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        let rec = self.rec.clone();
        let mut close = false;
        let Some(rp) = self.replay.as_mut() else { return };
        ui.horizontal(|ui| {
            let name = rp.path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            ui.label(theme::text(ui, "REPLAY", Tone::Info)).on_hover_text(format!(
                "{}\n{} frames",
                rp.path.display(),
                rp.len()
            ));
            let play = if rp.playing { t.pause } else { t.play };
            if theme::fixed_button(ui, play, &[t.pause, t.play]).on_hover_text(t.replay_tip).clicked() {
                rp.play(!rp.playing);
            }
            // 글자 폭이 바뀌지 않게 끝 시각 자리수에 맞춘다
            let end = fmt::time_us(rp.end_us());
            ui.label(RichText::new(format!("{:>w$} / {end}", fmt::time_us(rp.cur_us), w = end.len())).monospace())
                .on_hover_text(format!("{} / {} frames", rp.pos(), rp.len()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("×").on_hover_text(t.close_replay).clicked() {
                    close = true;
                }
                ui.label(theme::text(ui, &name, Tone::Dim));
                theme::sep(ui);
                ui.checkbox(&mut rp.looping, t.loop_play);
                let mut speed = rp.speed;
                egui::ComboBox::from_id_salt("replay_speed").selected_text(speed_label(speed)).width(64.0).show_ui(
                    ui,
                    |ui| {
                        for s in SPEEDS {
                            ui.selectable_value(&mut speed, s, speed_label(s));
                        }
                    },
                );
                if speed != rp.speed {
                    rp.set_speed(speed);
                }
                let w = ui.available_width();
                timeline(ui, rp, &rec, w, (t.replay_bar_tip, t.replay_band_tip));
            });
        });
        if close {
            self.close_replay();
        }
    }
}

/// 확대했을 때 위쪽 띠(파일 전체 중 보이는 구간)의 두께와, 잡을 수 있는 높이.
const BAND: f32 = 4.0;
const BAND_HIT: f32 = 8.0;

/// 진행바. 누르거나 끄는 동안 매 화면 커서를 옮긴다. 휠: 확대 · 축소 (마우스 자리 그대로), 가로 휠 · Shift+휠: 옮기기.
/// 확대했으면 위쪽 띠가 스크롤 막대: 파란 구간을 끌면 보이는 구간이 옮겨지고, 띠의 다른 곳을 누르면 그 자리로.
fn timeline(ui: &mut egui::Ui, rp: &mut Replay, rec: &crate::recorder::Shared, w: f32, tips: (&str, &str)) {
    let (tip, band_tip) = tips;
    let h = ui.spacing().interact_size.y + 4.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w.max(60.0), h), Sense::click_and_drag());
    let file_end = rp.end_us().max(1) as f64;

    // 위쪽 띠: 진행바보다 나중에 등록해서 위에 놓인다 (여기를 누르면 커서는 움직이지 않는다)
    let mut band_active = false;
    if let Some((a, b)) = rp.view {
        let hit = Rect::from_min_max(rect.left_top(), pos2(rect.right(), rect.top() + BAND_HIT));
        let br = ui.interact(hit, ui.scope_id().with("replay_band"), Sense::click_and_drag());
        let fx = |t: u64| rect.left() + (t as f64 / file_end) as f32 * rect.width();
        let on_seg = |x: f32| (fx(a) - 3.0..=fx(b) + 3.0).contains(&x);
        if br.dragged() {
            rp.pan((br.drag_delta().x as f64 / rect.width() as f64 * file_end) as i64);
        } else if br.clicked() {
            if let Some(p) = br.interact_pointer_pos().filter(|p| !on_seg(p.x)) {
                // 누른 자리가 가운데 오게
                let at = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * file_end;
                rp.pan((at - (a + b) as f64 / 2.0) as i64);
            }
        }
        band_active = br.hovered() || br.dragged();
        if br.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if br.hover_pos().is_some_and(|p| on_seg(p.x)) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        br.on_hover_text(band_tip);
    }

    // 휠: 다른 곳이 스크롤되지 않게 가져간다
    if resp.contains_pointer() {
        let (d, zoom) = ui.input_mut(|i| {
            let d = std::mem::take(&mut i.smooth_scroll_delta);
            (d, i.zoom_delta())
        });
        let (a, b) = rp.view_range();
        let span = (b - a).max(1) as f64;
        if d.x != 0.0 {
            rp.pan((-d.x as f64 / rect.width() as f64 * span) as i64);
        }
        let factor = (-d.y as f64 * 0.004).exp() / zoom as f64;
        if factor != 1.0 {
            if let Some(hp) = ui.input(|i| i.pointer.hover_pos()) {
                let at = a + (((hp.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * span) as u64;
                rp.zoom(at, factor);
            }
        }
    }

    // 누르거나 끄는 중: 그 시각으로. 진행바 밖으로 끌면 보이는 구간을 그쪽으로 민다.
    rp.scrubbing = resp.is_pointer_button_down_on();
    if rp.scrubbing {
        if let Some(p) = resp.interact_pointer_pos() {
            let out = if p.x > rect.right() {
                p.x - rect.right()
            } else if p.x < rect.left() {
                p.x - rect.left()
            } else {
                0.0
            };
            if out != 0.0 && rp.view.is_some() {
                let (a, b) = rp.view_range();
                let dt = ui.input(|i| i.stable_dt).min(0.1) as f64;
                // 멀리 끌수록 빨리: 100 px 밖이면 1 초에 보이는 폭만큼
                rp.pan(((b - a) as f64 * out as f64 / 100.0 * dt) as i64);
                ui.ctx().request_repaint();
            }
            let (a, b) = rp.view_range();
            let f = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64;
            rp.seek(&mut rec.lock(), a + (f * (b - a) as f64) as u64);
        }
    } else {
        rp.follow_cursor(); // 재생 · 화살표로 커서가 구간 밖으로 나가면 따라간다
    }

    let (a, b) = rp.view_range();
    let span = (b - a).max(1) as f64;
    let x_of = |t: u64| rect.left() + ((t as f64 - a as f64) / span) as f32 * rect.width();
    let t_of = |x: f32| a + (((x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * span) as u64;

    let v = ui.visuals();
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2.0, v.extreme_bg_color);
    // 확대했으면 위쪽 띠에 파일 전체 중 보이는 구간 (가리키거나 끄는 중이면 굵게)
    let band = if band_active { BAND_HIT - 2.0 } else { BAND };
    let zoomed = rp.view.is_some();
    if zoomed {
        let fx = |t: u64| rect.left() + (t as f64 / file_end) as f32 * rect.width();
        let top = Rect::from_min_max(rect.left_top(), pos2(rect.right(), rect.top() + band));
        p.rect_filled(top, 0.0, theme::tone(ui, Tone::Dim).gamma_multiply(0.35));
        let seg = Rect::from_min_max(pos2(fx(a), top.top()), pos2(fx(b).max(fx(a) + 2.0), top.bottom()));
        p.rect_filled(seg, 1.0, theme::tone(ui, Tone::Info));
        // 파일 전체 중 커서 자리 (보이는 구간 밖이어도)
        let cx = fx(rp.cur_us).clamp(rect.left() + 1.0, rect.right() - 1.0);
        p.line_segment(
            [pos2(cx, top.top()), pos2(cx, top.bottom() + 3.0)],
            Stroke::new(2.0, theme::tone(ui, Tone::Warn)),
        );
    }
    // 밑그림: 픽셀 열마다 프레임 수 (제곱근으로 눌러서 적은 곳도 보이게)
    let cols = rect.width().max(1.0) as usize;
    let counts = rp.counts(a, b, cols);
    let maxc = counts.iter().copied().max().unwrap_or(0).max(1) as f32;
    let cur_x = x_of(rp.cur_us);
    let played = theme::tone(ui, Tone::Info).gamma_multiply(0.55);
    let ahead = theme::tone(ui, Tone::Dim).gamma_multiply(0.45);
    let inner_h = rect.height() - 4.0 - if zoomed { band } else { 0.0 };
    for (c, &m) in counts.iter().enumerate() {
        if m == 0 {
            continue;
        }
        let bh = ((m as f32 / maxc).sqrt() * inner_h).max(1.0);
        let x = rect.left() + c as f32 + 0.5;
        let col = if x <= cur_x { played } else { ahead };
        p.line_segment([pos2(x, rect.bottom() - 2.0), pos2(x, rect.bottom() - 2.0 - bh)], Stroke::new(1.0, col));
    }
    p.rect_stroke(rect, 2.0, v.widgets.noninteractive.bg_stroke, egui::StrokeKind::Inside);
    // 커서 (보이는 구간 안일 때)
    if (a..=b).contains(&rp.cur_us) {
        let cc = theme::tone(ui, Tone::Warn);
        p.line_segment([pos2(cur_x, rect.top()), pos2(cur_x, rect.bottom())], Stroke::new(2.0, cc));
        let y = rect.top() + if zoomed { band } else { 0.0 } + 2.0;
        p.rect_filled(Rect::from_center_size(pos2(cur_x, y), vec2(8.0, 4.0)), 1.0, cc);
    }
    // 마우스 위치: 가는 선과 그 자리의 시각을 선 옆에 바로 (풍선 글은 늦게 뜬다). 커서 위에 그린다.
    if let Some(hp) = resp.hover_pos() {
        p.line_segment(
            [pos2(hp.x, rect.top()), pos2(hp.x, rect.bottom())],
            Stroke::new(1.0, theme::tone(ui, Tone::Dim)),
        );
        let ht = t_of(hp.x);
        // 2 초보다 좁게 확대하면 µs 까지 (한 픽셀이 1 ms 보다 작다)
        let s = if span < 2e6 { format!("{}{:03}", fmt::time_us(ht), ht % 1000) } else { fmt::time_us(ht) };
        let g = p.layout_no_wrap(s, egui::TextStyle::Small.resolve(ui.style()), theme::tone(ui, Tone::Head));
        let pad = vec2(4.0, 1.0);
        let size = g.size() + pad * 2.0;
        // 선 오른쪽에, 자리가 모자라면 왼쪽에
        let x = if hp.x + 6.0 + size.x <= rect.right() - 2.0 { hp.x + 6.0 } else { hp.x - 6.0 - size.x };
        let top = if zoomed { BAND } else { 0.0 };
        let y = rect.top() + top + (rect.height() - top - size.y) / 2.0;
        let lr = Rect::from_min_size(pos2(x, y), size);
        p.rect_filled(lr, 2.0, v.window_fill);
        p.rect_stroke(lr, 2.0, v.widgets.noninteractive.bg_stroke, egui::StrokeKind::Inside);
        p.galley(lr.min + pad, g, theme::tone(ui, Tone::Head));
        let range = if zoomed { format!("{} – {}\n", fmt::time_us(a), fmt::time_us(b)) } else { String::new() };
        resp.on_hover_text_at_pointer(format!("{range}{tip}"));
    }
}
