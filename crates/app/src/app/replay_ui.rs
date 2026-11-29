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
                timeline(ui, rp, &rec, w, t.replay_bar_tip);
            });
        });
        if close {
            self.close_replay();
        }
    }
}

/// 진행바. 누르거나 끄는 동안 매 화면 커서를 옮긴다.
fn timeline(ui: &mut egui::Ui, rp: &mut Replay, rec: &crate::recorder::Shared, w: f32, tip: &str) {
    let h = ui.spacing().interact_size.y + 4.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w.max(60.0), h), Sense::click_and_drag());
    let end = rp.end_us().max(1);
    let x_of = |t: u64| rect.left() + (t as f64 / end as f64) as f32 * rect.width();
    let t_of = |x: f32| (((x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * end as f64) as u64;

    // 누르거나 끄는 중: 그 시각으로
    rp.scrubbing = resp.is_pointer_button_down_on();
    if rp.scrubbing {
        if let Some(p) = resp.interact_pointer_pos() {
            rp.seek(&mut rec.lock(), t_of(p.x));
        }
    }

    let v = ui.visuals();
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2.0, v.extreme_bg_color);
    // 밑그림: 픽셀 열마다 그 구간의 가장 많은 칸 (제곱근으로 눌러서 적은 곳도 보이게)
    let cols = rect.width().max(1.0) as usize;
    let n = rp.hist.len();
    let maxc = rp.hist.iter().copied().max().unwrap_or(0).max(1) as f32;
    let cur_x = x_of(rp.cur_us);
    let played = theme::tone(ui, Tone::Info).gamma_multiply(0.55);
    let ahead = theme::tone(ui, Tone::Dim).gamma_multiply(0.45);
    let inner_h = rect.height() - 4.0;
    for c in 0..cols {
        let (a, b) = (c * n / cols, ((c + 1) * n / cols).max(c * n / cols + 1).min(n));
        let m = rp.hist[a..b].iter().copied().max().unwrap_or(0);
        if m == 0 {
            continue;
        }
        let bh = ((m as f32 / maxc).sqrt() * inner_h).max(1.0);
        let x = rect.left() + c as f32 + 0.5;
        let col = if x <= cur_x { played } else { ahead };
        p.line_segment([pos2(x, rect.bottom() - 2.0), pos2(x, rect.bottom() - 2.0 - bh)], Stroke::new(1.0, col));
    }
    p.rect_stroke(rect, 2.0, v.widgets.noninteractive.bg_stroke, egui::StrokeKind::Inside);
    // 마우스 위치: 가는 선과 그 시각
    let resp = if let Some(hp) = resp.hover_pos() {
        p.line_segment(
            [pos2(hp.x, rect.top()), pos2(hp.x, rect.bottom())],
            Stroke::new(1.0, theme::tone(ui, Tone::Dim)),
        );
        let ht = t_of(hp.x);
        resp.on_hover_text_at_pointer(format!("{}\n{tip}", fmt::time_us(ht)))
    } else {
        resp
    };
    // 커서
    let cc = theme::tone(ui, Tone::Warn);
    p.line_segment([pos2(cur_x, rect.top()), pos2(cur_x, rect.bottom())], Stroke::new(2.0, cc));
    p.rect_filled(Rect::from_center_size(pos2(cur_x, rect.top() + 2.0), vec2(8.0, 4.0)), 1.0, cc);
    let _ = resp;
}
