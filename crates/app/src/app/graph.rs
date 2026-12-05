//! 신호 그래프. 고른 신호마다 띠 하나(자기 Y 범위), 시간 축은 같이 쓴다.
//!
//! 모양 · 동작은 baram-term(retro-ui `plot.py`)과 맞췄다:
//! - 1-2-5 간격 눈금, 0 기준선, 범례 ■, 일시정지면 PAUSED.
//! - 점이 많으면 픽셀 열마다 최소 · 최대 두 점만 남긴다 (스파이크 보존).
//! - Y 자동 범위: 벗어나면 바로 넓히고, 좁히는 건 1 초 동안 유지될 때만 (눈금이 흔들리지 않게).
//!
//! 데이터는 기록(Recorder)에서 새로 들어온 프레임만 해석해 덧붙인다 (트레이스 필터와 같은 방식).
//! 기록을 지우거나 파일로 바꾸면(`generation`) 처음부터 다시 만든다.

use std::collections::VecDeque;
use std::time::Instant;

use baram_can_core::signal::{fmt_phys, Db};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};

use crate::recorder::Recorder;
use crate::theme::{self, Tone};

/// 띠 하나에 남기는 최대 점 수.
const MAX_POINTS: usize = 200_000;
/// 고를 수 있는 시간 구간 (초). 0 이면 전부.
pub const WINDOWS: [f64; 6] = [1.0, 5.0, 10.0, 30.0, 60.0, 0.0];

/// 그릴 신호: 채널 이름 · 메시지 ID · 신호 이름. 채널은 이름으로 (번호는 실행마다 바뀐다).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SigKey {
    pub ch: String,
    pub ext: bool,
    pub id: u32,
    pub sig: String,
}

struct Series {
    key: SigKey,
    pts: VecDeque<(f64, f64)>,
    auto: AutoRange,
}

/// TRACE · 신호 창에서 마우스로 가리키는 것. 그 신호(sig 가 없으면 그 메시지의 모든 신호) 띠를 강조한다.
#[derive(Debug, Clone, PartialEq)]
pub struct Highlight {
    pub ch: String,
    pub ext: bool,
    pub id: u32,
    pub sig: Option<String>,
}

impl Highlight {
    fn matches(&self, k: &SigKey) -> bool {
        k.ch == self.ch && k.ext == self.ext && k.id == self.id && self.sig.as_ref().is_none_or(|s| *s == k.sig)
    }
}

/// 그래프 상태 (점은 저장하지 않는다. 고른 신호 목록은 설정에).
pub struct Graph {
    series: Vec<Series>,
    scanned: u64,
    generation: u64,
    /// 정지 화면에서 확대 · 이동한 구간. None 이면 최근 구간을 따라간다.
    view: Option<(f64, f64)>,
    /// 마우스가 가리키는 시각 (세로 커서).
    hover_t: Option<f64>,
    /// 다른 곳에서 가리키는 신호 (지난 화면). 그 띠의 제목 줄을 선택색으로, 선을 굵게.
    pub highlight: Option<Highlight>,
    /// 한 줄 요약에서 마우스를 올린 칸 (지난 화면).
    chip_hover: Option<usize>,
    /// 한 줄 요약에서 오른쪽 클릭 메뉴가 열린 칸 (지난 화면).
    chip_menu: Option<usize>,
    /// 누른 제목 줄(칸)의 신호. 앱이 가져가 TRACE 에서 그 줄을 강조한다.
    pub clicked: Option<SigKey>,
    /// TRACE 에서 강조 중인 신호: 그 띠도 선택색으로 둔다.
    pub focus: Option<SigKey>,
}

impl Default for Graph {
    fn default() -> Self {
        Self {
            series: Vec::new(),
            scanned: 0,
            generation: u64::MAX,
            view: None,
            hover_t: None,
            highlight: None,
            chip_hover: None,
            chip_menu: None,
            clicked: None,
            focus: None,
        }
    }
}

impl Graph {
    /// 설정의 목록에 맞춘다 (더하거나 빼면 점을 처음부터 다시 만든다).
    /// 확대 · 이동한 구간이 있나 (따라가기 단추를 보일 때).
    pub fn has_view(&self) -> bool {
        self.view.is_some()
    }

    pub fn follow(&mut self) {
        self.view = None;
    }

    pub fn is_empty(&self) -> bool {
        self.series.is_empty()
    }

    pub fn sync_keys(&mut self, keys: &[SigKey]) {
        let same = self.series.len() == keys.len() && self.series.iter().zip(keys).all(|(s, k)| &s.key == k);
        if !same {
            self.series = keys
                .iter()
                .map(|k| Series { key: k.clone(), pts: VecDeque::new(), auto: AutoRange::default() })
                .collect();
            self.generation = u64::MAX; // 다음 update 에서 처음부터
        }
    }

    /// 새로 들어온 프레임을 해석해 덧붙인다.
    pub fn update(&mut self, rec: &Recorder, db: &Db) {
        if self.series.is_empty() {
            return;
        }
        let msgs = &rec.msgs;
        if self.generation != rec.generation {
            self.generation = rec.generation;
            self.scanned = msgs.first_seq();
            for s in &mut self.series {
                s.pts.clear();
                s.auto = AutoRange::default();
            }
        }
        // 리플레이가 뒤로 갔으면 남은 마지막 프레임보다 뒤의 점을 버린다 (리플레이는 시각으로 자른다)
        if self.scanned > msgs.next_seq() {
            let keep = msgs.get_seq(msgs.next_seq().wrapping_sub(1)).map(|e| e.t_us as f64 / 1e6);
            for s in &mut self.series {
                while s.pts.back().is_some_and(|p| keep.is_none_or(|k| p.0 > k)) {
                    s.pts.pop_back();
                }
            }
            self.scanned = msgs.next_seq();
        }
        // 채널 이름 → 번호, 신호 정의를 띠마다 한 번 찾아 둔다
        let plan: Vec<Option<(u8, &baram_can_core::signal::Signal)>> = self
            .series
            .iter()
            .map(|s| {
                let ch = rec.names.iter().find(|(_, n)| **n == s.key.ch).map(|(id, _)| *id)?;
                let sig = db.find(s.key.ext, s.key.id)?.signals.iter().find(|g| g.name == s.key.sig)?;
                Some((ch, sig))
            })
            .collect();
        for seq in self.scanned.max(msgs.first_seq())..msgs.next_seq() {
            let Some(e) = msgs.get_seq(seq) else { continue };
            // 표시 줄(오류 · 놓친 것)은 id 칸에 다른 내용이 있다
            if !e.dir.is_frame() {
                continue;
            }
            let ext = e.frame.id_type == baram_can_proto::can::IdType::Ext;
            for (s, p) in self.series.iter_mut().zip(&plan) {
                let Some((ch, sig)) = p else { continue };
                if e.ch != *ch || e.frame.id != s.key.id || ext != s.key.ext {
                    continue;
                }
                if let Some(raw) = sig.raw(e.frame.payload()) {
                    s.pts.push_back((e.t_us as f64 / 1e6, sig.phys(raw)));
                    if s.pts.len() > MAX_POINTS {
                        s.pts.pop_front();
                    }
                }
            }
        }
        self.scanned = msgs.next_seq();
    }

    /// 그린다. 돌려주는 값: 띠를 지운다면 그 번호.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        t: &crate::i18n::Tr,
        db: &Db,
        window_s: f64,
        paused: bool,
        cursor_s: Option<f64>,
    ) -> Option<usize> {
        // 오른쪽 끝: 리플레이면 커서, 아니면 마지막 점
        let latest = cursor_s
            .unwrap_or_else(|| self.series.iter().filter_map(|s| s.pts.back().map(|p| p.0)).fold(f64::NAN, f64::max));
        let earliest = self.series.iter().filter_map(|s| s.pts.front().map(|p| p.0)).fold(f64::NAN, f64::min);
        if !paused {
            self.view = None; // 다시 시작하면 따라가기로
        }
        let (x0, x1) = match self.view {
            Some(v) => v,
            None if !latest.is_finite() => (0.0, window_s.max(1.0)),
            None if window_s <= 0.0 => (earliest, latest.max(earliest + 1e-3)),
            // 0 초보다 앞은 보이지 않게: 기록이 구간보다 짧으면 [0, 구간]
            None => {
                let x0 = (latest - window_s).max(0.0);
                (x0, x0 + window_s)
            }
        };
        let n = self.series.len();
        let gutter = 76.0;
        let label_h = ui.text_style_height(&egui::TextStyle::Small) + 4.0;
        let avail = ui.available_size();
        // 남은 높이를 띠들이 나눠 갖는다 (띠 사이 간격 · 맨 아래 시간 눈금 줄 몫을 빼고). 띠가 많으면 얇아진다.
        let gap = ui.spacing().item_spacing.y;
        let strip_h = (avail.y - label_h - gap * n as f32) / n.max(1) as f32;
        // 자리가 모자라면(작은 창 · 띠가 많음) 띠 대신 한 줄 요약: ■ 이름 값.
        // 띠를 억지로 그리면 패널이 내용에 맞춰 커져 아래 패널 · 상태 줄을 밀어낸다.
        if strip_h < label_h * 2.5 {
            let mut compact_remove = None;
            let mut hovered = None;
            let mut clicked = None;
            let mut menu = None;
            ui.horizontal_wrapped(|ui| {
                for (i, s) in self.series.iter().enumerate() {
                    let sig = db.find(s.key.ext, s.key.id).and_then(|m| m.signals.iter().find(|g| g.name == s.key.sig));
                    let v = match (sig, s.pts.back()) {
                        (Some(g), Some(p)) => format!("{} {}", fmt_phys(g, p.1), g.unit),
                        _ => "-".into(),
                    };
                    // 신호마다 같은 여백의 칸. 다른 곳에서 가리키면 칸 전체를 선택색으로 (글자 폭만 칠하면 들쭉날쭉했다)
                    // 마우스를 올린 칸도 (지난 화면에 올린 것)
                    let hl = self.highlight.as_ref().is_some_and(|h| h.matches(&s.key))
                        || self.chip_hover == Some(i)
                        || self.chip_menu == Some(i)
                        || self.focus.as_ref() == Some(&s.key);
                    let fill = if hl { ui.visuals().selection.bg_fill } else { egui::Color32::TRANSPARENT };
                    let chip =
                        egui::Frame::NONE.fill(fill).inner_margin(egui::Margin::symmetric(6, 2)).show(ui, |ui| {
                            let text = format!("■ {} {v}", s.key.sig);
                            ui.label(egui::RichText::new(text).color(theme::series(ui, i)));
                        });
                    // 칸에서 오른쪽 클릭 → 빼기
                    let r = chip.response.interact(Sense::click()).on_hover_text(t.plot_title_tip);
                    if r.hovered() {
                        hovered = Some(i);
                    }
                    if r.clicked() {
                        clicked = Some(s.key.clone());
                    }
                    let open = r
                        .context_menu(|ui| {
                            if ui.button(t.remove_plot).clicked() {
                                compact_remove = Some(i);
                                ui.close();
                            }
                        })
                        .is_some();
                    if open {
                        menu = Some(i);
                    }
                }
            });
            if self.chip_hover != hovered {
                self.chip_hover = hovered;
                ui.ctx().request_repaint();
            }
            if clicked.is_some() {
                self.clicked = clicked;
            }
            if self.chip_menu != menu {
                self.chip_menu = menu;
                ui.ctx().request_repaint();
            }
            if !paused {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
            return compact_remove;
        }
        let mut remove = None;
        let now = Instant::now();
        let mut hover_t = None;
        let (mut new_view, mut zoom_at) = (None, None::<(f64, f32)>);

        for i in 0..n {
            let color = theme::series(ui, i);
            let last_strip = i + 1 == n;
            // 마지막 띠는 아래에 시간 눈금 자리까지 (따로 할당하면 스크롤 밖으로 밀릴 수 있다)
            let h_here = if last_strip { strip_h + label_h } else { strip_h };
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail.x, h_here), Sense::click_and_drag());
            let bottom_pad = if last_strip { label_h } else { 4.0 };
            // 제목 줄 아래에 조금 띄워 그림 영역 (맨 위 눈금 숫자가 제목에 붙지 않게)
            let title_bottom = rect.top() + label_h;
            let top = title_bottom + 6.0;
            // 띠가 아주 낮으면(작은 창) 그림 영역이 뒤집히지 않게 최소 1 픽셀
            let plot = Rect::from_min_max(
                Pos2::new(rect.left() + gutter, top),
                Pos2::new(rect.right() - 4.0, (rect.bottom() - bottom_pad).max(top + 1.0)),
            );
            // 제목 줄: 마우스를 올리면 선택색, 오른쪽 클릭 메뉴로 빼기 (띠의 끌기 · 확대보다 먼저 받는다)
            let title_row = Rect::from_min_max(rect.left_top(), Pos2::new(rect.right(), title_bottom));
            let title_resp = ui
                .interact(title_row, ui.scope_id().with(("graph_title", i)), Sense::click())
                .on_hover_text(t.plot_title_tip);
            // 누르면 TRACE 에서 이 신호가 있는 줄을 강조 (앱이 가져간다)
            if title_resp.clicked() {
                self.clicked = Some(self.series[i].key.clone());
            }
            // 메뉴가 열려 있는 동안에도 이 줄을 선택색으로 (마우스가 메뉴로 넘어가도)
            let menu_open = title_resp
                .context_menu(|ui| {
                    if ui.button(t.remove_plot).clicked() {
                        remove = Some(i);
                        ui.close();
                    }
                })
                .is_some();
            let hl = self.highlight.as_ref().is_some_and(|h| h.matches(&self.series[i].key))
                || title_resp.hovered()
                || menu_open
                || self.focus.as_ref() == Some(&self.series[i].key);
            let s = &mut self.series[i];
            // 범례 줄: ■ 메시지.신호 (채널)  지금 값
            let sig = db.find(s.key.ext, s.key.id).and_then(|m| m.signals.iter().find(|g| g.name == s.key.sig));
            let last = s.pts.back().map(|p| p.1);
            let value = match (sig, last) {
                (Some(g), Some(v)) => format!("{} {}", fmt_phys(g, v), g.unit),
                _ => "-".into(),
            };
            let painter = ui.painter_at(rect);
            let font = egui::TextStyle::Body.resolve(ui.style());
            let small = egui::TextStyle::Small.resolve(ui.style());
            let dim = theme::tone(ui, Tone::Dim);
            // 다른 곳(TRACE · 신호 창)에서 가리키는 신호: 제목 줄을 선택색으로
            let head = if hl {
                let sel = ui.visuals().selection;
                painter.rect_filled(title_row, 0.0, sel.bg_fill);
                sel.stroke.color
            } else {
                theme::tone(ui, Tone::Head)
            };
            painter.text(
                rect.left_top() + Vec2::new(theme::TEXT_INSET, 0.0),
                egui::Align2::LEFT_TOP,
                "■",
                font.clone(),
                color,
            );
            let title = format!("{}  ({})", s.key.sig, s.key.ch);
            painter.text(
                rect.left_top() + Vec2::new(theme::TEXT_INSET + 18.0, 0.0),
                egui::Align2::LEFT_TOP,
                title,
                font.clone(),
                head,
            );
            painter.text(Pos2::new(plot.right(), rect.top()), egui::Align2::RIGHT_TOP, value, font.clone(), color);

            // 보이는 구간의 Y 범위
            let (dmin, dmax) = s
                .pts
                .iter()
                .filter(|p| p.0 >= x0 && p.0 <= x1)
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.1), b.max(p.1)));
            let (lo, hi) = s.auto.update(dmin, dmax, now);
            let grid = ui.visuals().widgets.noninteractive.bg_stroke.color;
            painter.rect_filled(plot, 0.0, theme::pal(ui).bg);
            let to_y = |v: f64| plot.bottom() - ((v - lo) / (hi - lo)) as f32 * plot.height();
            let to_x = |t: f64| plot.left() + ((t - x0) / (x1 - x0)) as f32 * plot.width();
            // 띠가 낮으면 눈금 글자가 겹치지 않게 줄인다 (눈금 사이 최소 18, 적어도 둘: 숫자는 그림 영역 안으로 당겨 겹치지 않는다)
            let max_y_ticks = ((plot.height() / 18.0) as usize).max(2);
            let step = nice_step(hi - lo, max_y_ticks);
            // 앞 숫자와 글자 높이보다 가까우면 숫자는 빼고 선만 (작은 띠에서 숫자가 겹쳤다)
            let mut last_label: Option<f32> = None;
            for v in nice_ticks(lo, hi, max_y_ticks) {
                let y = to_y(v);
                painter.hline(plot.x_range(), y, Stroke::new(1.0, grid));
                // 숫자가 그림 영역 위 · 아래로 넘지 않게 (넘으면 제목 줄 · 시간 눈금에 붙었다)
                let half = small.size * 0.6;
                let ty = y.clamp(plot.top() + half, (plot.bottom() - half).max(plot.top() + half));
                if last_label.is_some_and(|l| (l - ty).abs() < small.size) {
                    continue;
                }
                last_label = Some(ty);
                painter.text(
                    Pos2::new(plot.left() - 6.0, ty),
                    egui::Align2::RIGHT_CENTER,
                    format_tick(v, step),
                    small.clone(),
                    dim,
                );
            }
            if lo < 0.0 && hi > 0.0 {
                painter.hline(plot.x_range(), to_y(0.0), Stroke::new(1.0, dim));
            }
            let xt = ((plot.width() / 90.0) as usize).max(2);
            for t in nice_ticks(x0, x1, xt) {
                painter.vline(to_x(t), plot.y_range(), Stroke::new(1.0, grid));
            }
            // 선 (픽셀 열마다 최소 · 최대)
            let pts = decimate(&s.pts, x0, x1, plot.width().max(2.0) as usize);
            let line: Vec<Pos2> = pts.iter().map(|&(t, v)| Pos2::new(to_x(t), to_y(v))).collect();
            if line.len() >= 2 {
                ui.painter_at(plot).add(egui::Shape::line(line, Stroke::new(if hl { 2.5 } else { 1.5 }, color)));
            } else if let Some(p) = line.first() {
                ui.painter_at(plot).circle_filled(*p, 2.0, color);
            }
            painter.rect_stroke(plot, 0.0, Stroke::new(1.0, grid), egui::StrokeKind::Inside);

            // 마우스: 세로 커서 · 그 시각의 값, 정지 중이면 끌어서 이동 · 휠로 확대, 오른쪽 클릭 → 빼기
            if let Some(pos) = resp.hover_pos().filter(|p| plot.contains(*p)) {
                hover_t = Some(x0 + ((pos.x - plot.left()) / plot.width()) as f64 * (x1 - x0));
                let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                if paused && scroll != 0.0 {
                    zoom_at = Some((hover_t.unwrap_or(x0), scroll));
                }
            }
            if paused && resp.dragged() {
                let dt = -(resp.drag_delta().x / plot.width()) as f64 * (x1 - x0);
                new_view = Some((x0 + dt, x1 + dt));
            }
            if let Some(t) = self.hover_t {
                if t >= x0 && t <= x1 {
                    let x = to_x(t);
                    painter.vline(x, plot.y_range(), Stroke::new(1.0, dim));
                    // 그 시각 바로 앞의 값
                    let idx = s.pts.partition_point(|p| p.0 <= t);
                    if idx > 0 {
                        let (_, v) = s.pts[idx - 1];
                        let txt = sig.map_or_else(|| format!("{v}"), |g| format!("{} {}", fmt_phys(g, v), g.unit));
                        painter.text(
                            Pos2::new(x + 6.0, plot.top() + 2.0),
                            egui::Align2::LEFT_TOP,
                            txt,
                            small.clone(),
                            head,
                        );
                    }
                }
            }
            resp.context_menu(|ui| {
                if ui.button(t.remove).clicked() {
                    remove = Some(i);
                    ui.close();
                }
            });
            // 시간 눈금은 마지막 띠 아래에만
            if last_strip {
                let step = nice_step(x1 - x0, xt);
                let band = Rect::from_min_max(Pos2::new(rect.left(), plot.bottom()), rect.right_bottom());
                for t in nice_ticks(x0, x1, xt) {
                    painter_text_x(ui, band, to_x(t), &format!("{}s", format_tick(t, step)), &small, dim);
                }
            }
        }
        self.hover_t = hover_t;
        if let Some(v) = new_view {
            self.view = Some(v);
        }
        if let Some((t, scroll)) = zoom_at {
            let k = (1.0 - scroll as f64 * 0.002).clamp(0.5, 2.0);
            self.view = Some((t - (t - x0) * k, t + (x1 - t) * k));
        }
        if !paused && n > 0 {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        }
        remove
    }
}

fn painter_text_x(ui: &egui::Ui, rect: Rect, x: f32, text: &str, font: &egui::FontId, color: Color32) {
    ui.painter_at(rect).text(Pos2::new(x, rect.center().y), egui::Align2::CENTER_CENTER, text, font.clone(), color);
}

/// 자동 Y 범위 (baram-term `AutoRange` 와 같음). 넓히기는 바로, 좁히기는 1 초 유지될 때만.
#[derive(Default)]
struct AutoRange {
    lo: Option<f64>,
    hi: Option<f64>,
    shrink_since: Option<Instant>,
}

impl AutoRange {
    fn update(&mut self, dmin: f64, dmax: f64, now: Instant) -> (f64, f64) {
        if !(dmin.is_finite() && dmax.is_finite()) {
            return match (self.lo, self.hi) {
                (Some(l), Some(h)) => (l, h),
                _ => (-1.0, 1.0),
            };
        }
        let (mut dmin, mut dmax) = (dmin, dmax);
        if dmax <= dmin {
            dmin -= 0.5;
            dmax += 0.5;
        }
        let pad = (dmax - dmin) * 0.05;
        let (tlo, thi) = (dmin - pad, dmax + pad);
        match (self.lo, self.hi) {
            (Some(lo), Some(hi)) if tlo < lo || thi > hi => {
                self.lo = Some(lo.min(tlo));
                self.hi = Some(hi.max(thi));
                self.shrink_since = None;
            }
            (Some(lo), Some(hi)) if (thi - tlo) < (hi - lo) * 0.7 => match self.shrink_since {
                None => self.shrink_since = Some(now),
                Some(t) if now.duration_since(t).as_secs_f64() >= 1.0 => {
                    self.lo = Some(tlo);
                    self.hi = Some(thi);
                    self.shrink_since = None;
                }
                _ => {}
            },
            (Some(_), Some(_)) => self.shrink_since = None,
            _ => {
                self.lo = Some(tlo);
                self.hi = Some(thi);
            }
        }
        (self.lo.unwrap_or(tlo), self.hi.unwrap_or(thi))
    }
}

/// 보이는 구간 [x0, x1] 을 폭 `width` 픽셀에 맞게 줄인다: 점이 많으면 픽셀 열마다 최소 · 최대 두 점
/// (열 안에서 내려가는 중이면 최대를 먼저). 가장자리 바로 밖의 점도 하나씩 넣어 선이 끝까지 이어진다.
fn decimate(pts: &VecDeque<(f64, f64)>, x0: f64, x1: f64, width: usize) -> Vec<(f64, f64)> {
    if pts.is_empty() || x1 <= x0 || width < 2 {
        return Vec::new();
    }
    let i0 = pts.partition_point(|p| p.0 < x0).saturating_sub(1);
    let i1 = (pts.partition_point(|p| p.0 <= x1) + 1).min(pts.len());
    let n = i1 - i0;
    if n <= width * 2 {
        return pts.range(i0..i1).copied().collect();
    }
    let mut out = Vec::with_capacity(width * 2 + 2);
    let col = |t: f64| (((t - x0) / (x1 - x0)) * (width - 1) as f64).floor() as i64;
    let mut i = i0;
    while i < i1 {
        let c = col(pts[i].0);
        let (start, mut j) = (i, i);
        let (mut mn, mut mx) = (pts[i], pts[i]);
        while j < i1 && col(pts[j].0) == c {
            if pts[j].1 < mn.1 {
                mn = pts[j];
            }
            if pts[j].1 > mx.1 {
                mx = pts[j];
            }
            j += 1;
        }
        let falling = pts[start].1 > pts[j - 1].1;
        if falling {
            out.extend([mx, mn]);
        } else {
            out.extend([mn, mx]);
        }
        i = j;
    }
    out
}

/// 1-2-5 간격.
fn nice_step(span: f64, max_ticks: usize) -> f64 {
    let raw = span / max_ticks.max(1) as f64;
    if raw <= 0.0 || !raw.is_finite() {
        return 1.0;
    }
    let mag = 10f64.powf(raw.log10().floor());
    for m in [1.0, 2.0, 5.0, 10.0] {
        if m * mag >= raw * (1.0 - 1e-9) {
            return m * mag;
        }
    }
    10.0 * mag
}

fn nice_ticks(lo: f64, hi: f64, max_ticks: usize) -> Vec<f64> {
    if !(lo.is_finite() && hi.is_finite()) || hi <= lo {
        return Vec::new();
    }
    let step = nice_step(hi - lo, max_ticks);
    let mut v = Vec::new();
    let mut i = (lo / step - 1e-9).ceil();
    while i * step <= hi + step * 1e-9 && v.len() < 100 {
        v.push(i * step);
        i += 1.0;
    }
    v
}

fn format_tick(v: f64, step: f64) -> String {
    let v = if v.abs() < step * 1e-9 { 0.0 } else { v };
    if v.abs() >= 1e6 || (step > 0.0 && step < 1e-4) {
        return format!("{v:.3e}");
    }
    let decimals = if step < 1.0 { (-step.log10().floor()) as usize } else { 0 };
    format!("{v:.decimals$}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks() {
        assert_eq!(nice_step(10.0, 5), 2.0);
        assert_eq!(nice_ticks(0.0, 10.0, 5), [0.0, 2.0, 4.0, 6.0, 8.0, 10.0]);
        assert_eq!(format_tick(0.25, 0.05), "0.25");
        assert_eq!(format_tick(1500.0, 500.0), "1500");
    }

    #[test]
    fn decimate_keeps_spikes() {
        // 1000 점에 스파이크 하나, 폭 10 → 최대 22 점, 스파이크 남음
        let pts: VecDeque<(f64, f64)> = (0..1000).map(|i| (i as f64, if i == 500 { 100.0 } else { 0.0 })).collect();
        let d = decimate(&pts, 0.0, 999.0, 10);
        assert!(d.len() <= 22, "{}", d.len());
        assert!(d.iter().any(|p| p.1 == 100.0));
    }

    #[test]
    fn auto_range_holds_before_shrinking() {
        let mut a = AutoRange::default();
        let t0 = Instant::now();
        let (lo, hi) = a.update(0.0, 100.0, t0);
        assert!(lo < 0.0 && hi > 100.0);
        // 값이 작아져도 1 초 전에는 그대로
        assert_eq!(a.update(0.0, 10.0, t0), (lo, hi));
        let later = t0 + std::time::Duration::from_millis(1100);
        let (_, hi2) = a.update(0.0, 10.0, later);
        assert!(hi2 < 20.0);
    }
}
