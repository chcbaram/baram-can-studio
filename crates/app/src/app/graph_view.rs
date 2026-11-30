//! 그래프 패널: 메인 화면에 붙었을 때와 별도 창일 때 같은 것을 그린다.
//!
//! 별도 창은 자기 주기로 그린다 (deferred viewport). 그래서 그래프가 쓰는 것을 `GraphView` 하나에 모아
//! `Arc<Mutex<_>>` 로 나눠 쓴다:
//! - 메인 화면 → 그래프: 고른 신호 · 신호 정의 · 구간 · 일시정지 · 리플레이 커서 · 강조 (매 화면 `App::sync_graph`)
//! - 그래프 → 메인 화면: 한 일(`GraphOut`) — 빼기 · 제목 줄 누르기 · 떼기/붙이기 · 구간 바꾸기 · 모두 빼기
//!
//! 데이터(기록)는 그래프가 그릴 때 직접 읽는다 (`Graph::update`). 잠금 순서: 그래프 → 기록 (반대로 잡지 않는다).

use std::sync::{Arc, Mutex, MutexGuard};

use baram_can_core::signal::Db;
use eframe::egui;

use super::graph::{Graph, SigKey, WINDOWS};
use crate::i18n::Tr;
use crate::recorder::Shared;
use crate::theme::{self, Tone};

/// 그래프가 한 일. 메인 화면이 가져가 설정에 반영한다.
#[derive(Default)]
pub struct GraphOut {
    pub remove: Option<SigKey>,
    pub clicked: Option<SigKey>,
    pub toggle_detach: bool,
    pub window: Option<f64>,
    pub remove_all: bool,
    /// 제목 막대의 × (그래프 숨기기).
    pub hide: bool,
}

impl GraphOut {
    pub fn is_empty(&self) -> bool {
        self.remove.is_none()
            && self.clicked.is_none()
            && !self.toggle_detach
            && self.window.is_none()
            && !self.remove_all
            && !self.hide
    }
}

pub struct GraphView {
    pub graph: Graph,
    pub rec: Shared,
    pub db: Db,
    pub keys: Vec<SigKey>,
    pub window_s: f64,
    /// 확대 · 이동할 수 있는 정지 상태 (라이브 일시정지, 리플레이는 재생 · 끄는 중이 아닐 때).
    pub paused: bool,
    /// PAUSED 글자를 보일까 (리플레이 중에는 안 보인다).
    pub show_paused: bool,
    /// 리플레이 커서 (초). 오른쪽 끝을 여기에 맞춘다.
    pub cursor_s: Option<f64>,
    pub t: &'static Tr,
    pub detached: bool,
    pub out: GraphOut,
}

/// 메인 화면과 별도 창이 같이 쓰는 그래프.
#[derive(Clone)]
pub struct SharedGraph(Arc<Mutex<GraphView>>);

impl SharedGraph {
    pub fn new(rec: Shared, t: &'static Tr) -> Self {
        Self(Arc::new(Mutex::new(GraphView {
            graph: Graph::default(),
            rec,
            db: Db::default(),
            keys: Vec::new(),
            window_s: 10.0,
            paused: false,
            show_paused: false,
            cursor_s: None,
            t,
            detached: false,
            out: GraphOut::default(),
        })))
    }

    pub fn lock(&self) -> MutexGuard<'_, GraphView> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// 그래프 패널 하나: 제목 · 도구 줄 · 띠들. 새로 들어온 프레임을 먼저 덧붙인다.
pub fn panel(ui: &mut egui::Ui, v: &mut GraphView) {
    let t = v.t;
    v.graph.sync_keys(&v.keys);
    {
        let r = v.rec.lock();
        v.graph.update(&r, &v.db);
    }
    // 제목 막대 오른쪽 끝 아이콘: 별도 창으로 떼기 ↔ 메인 화면에 붙이기
    let (icon, tip) = if v.detached {
        (theme::BarIcon::Dock, t.graph_dock_tip)
    } else {
        (theme::BarIcon::Detach, t.graph_detach_tip)
    };
    match theme::section_with_icons(ui, t.graph, &[(theme::BarIcon::Close, t.hide_panel_tip), (icon, tip)]) {
        Some(0) => v.out.hide = true,
        Some(_) => v.out.toggle_detach = true,
        None => {}
    }
    ui.horizontal(|ui| {
        ui.label(theme::text(ui, t.graph_window.to_uppercase(), Tone::Dim));
        let mut w = v.window_s;
        for x in WINDOWS {
            let label = if x == 0.0 { t.all.to_string() } else { format!("{x:.0}s") };
            ui.selectable_value(&mut w, x, label);
        }
        if w != v.window_s {
            v.window_s = w;
            v.out.window = Some(w);
        }
        theme::sep(ui);
        if ui.add_enabled(!v.keys.is_empty(), egui::Button::new(t.remove_all)).clicked() {
            v.out.remove_all = true;
        }
        if v.show_paused {
            ui.label(theme::text(ui, "PAUSED", Tone::Warn));
        }
        if v.graph.has_view() && ui.button(t.follow).clicked() {
            v.graph.follow();
        }
        ui.label(theme::text(ui, "?", Tone::Dim)).on_hover_text(t.graph_tip);
    });
    if v.graph.is_empty() {
        theme::inset(ui, |ui| ui.weak(t.graph_hint));
        return;
    }
    if let Some(i) = v.graph.ui(ui, t, &v.db, v.window_s, v.paused, v.cursor_s) {
        v.out.remove = v.keys.get(i).cloned();
    }
    if let Some(k) = v.graph.clicked.take() {
        v.out.clicked = Some(k);
    }
}
