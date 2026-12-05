//! 기록 필터 창 (Trace 메뉴 · 상태 줄의 FILTER). 규칙은 `baram_can_core::capfilter` (candump 표기).
//! 고치는 대로 바로 건다 (틀린 동안은 지난 필터 그대로). 버린 수는 채널마다.

use baram_can_core::capfilter::CapFilter;
use eframe::egui;

use super::App;
use crate::theme::{self, Tone};

impl App {
    /// 설정의 규칙을 기록기에 건다 (켜져 있고 맞는 규칙이 있을 때만). 버린 수는 0 부터.
    /// 틀린 규칙이면 Err (기록기의 필터는 그대로 둔다).
    pub(super) fn apply_capture_filter(&mut self) -> Result<(), (usize, String)> {
        let parsed = CapFilter::parse(&self.s.capture_filter).map_err(|e| (e.index, e.item))?;
        let mut r = self.rec.lock();
        r.filter = (self.s.capture_on && !parsed.is_empty()).then_some(parsed);
        r.dropped.clear();
        Ok(())
    }

    /// 채널마다 버린 수 (이름, 수) — 상태 줄 · 창에.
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

    pub(super) fn capture_dialog(&mut self, ctx: &egui::Context) {
        if !self.cap_win {
            return;
        }
        let t = self.t();
        let mut open = true;
        let mut changed = false;
        let dropped = self.capture_dropped();
        let place = std::mem::take(&mut self.cap_place);
        theme::window_centered(ctx, t.cap_title, &mut open, [520.0, 300.0], place, [true, false], |ui| {
            ui.horizontal(|ui| {
                changed |= ui.checkbox(&mut self.s.capture_on, t.cap_on).changed();
                let edit = egui::TextEdit::singleline(&mut self.s.capture_filter)
                    .hint_text("100-1FF, ~7DF, CAN1:7E0:7F0")
                    .desired_width(f32::INFINITY);
                changed |= ui.add(edit).changed();
            });
            // 해석 결과: 규칙 수 또는 틀린 곳
            match CapFilter::parse(&self.s.capture_filter) {
                Ok(f) => ui.label(theme::text(ui, (t.cap_rules)(f.len()), Tone::Dim)),
                Err(e) => ui.label(theme::text(ui, (t.cap_bad)(e.index, &e.item), Tone::Err)),
            };
            if let Some(d) = &dropped {
                let list = if d.is_empty() {
                    "0".to_string()
                } else {
                    d.iter().map(|(n, c)| format!("{n} {c}")).collect::<Vec<_>>().join(" · ")
                };
                ui.label(theme::text(ui, format!("{}: {list}", t.cap_dropped), Tone::Info));
            }
            theme::inset(ui, |ui| ui.label(theme::text(ui, t.cap_help, Tone::Dim)));
        });
        self.cap_win = open;
        if changed {
            // 틀린 동안은 걸지 않는다 (위에 빨갛게 보인다)
            let _ = self.apply_capture_filter();
        }
    }
}
