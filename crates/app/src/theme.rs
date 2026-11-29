//! 레트로 테마. 색 값은 baram-term retro-ui 의 `theme.py` 와 같다.
//!
//! 이 파일만 고치면 모양이 바뀌게 유지한다. 나중에 baram-ecat 과 공용 크레이트로 뺄 후보.

use std::sync::Arc;

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, Style, TextStyle, Visuals};

// dim · ok 는 그래프·상태 표시에서 쓸 예정.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub name: &'static str,
    pub bg: Color32,
    pub fg: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub border: Color32,
    pub border_focus: Color32,
    pub sel_bg: Color32,
    pub sel_fg: Color32,
    pub hover_bg: Color32,
    pub button_bg: Color32,
    pub button_fg: Color32,
    pub input_bg: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub error: Color32,
}

const fn c(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub const MONO: Palette = Palette {
    name: "mono",
    bg: c(0, 0, 0),
    fg: c(200, 200, 200),
    dim: c(120, 120, 120),
    accent: c(255, 255, 255),
    border: c(150, 150, 150),
    border_focus: c(255, 255, 255),
    sel_bg: c(220, 220, 220),
    sel_fg: c(0, 0, 0),
    hover_bg: c(48, 48, 48),
    button_bg: c(0, 0, 0),
    button_fg: c(200, 200, 200),
    input_bg: c(24, 24, 24),
    ok: c(255, 255, 255),
    warn: c(230, 230, 230),
    error: c(255, 85, 85),
};

pub const DOS_BLUE: Palette = Palette {
    name: "dos_blue",
    bg: c(0, 0, 170),
    fg: c(170, 170, 170),
    dim: c(85, 85, 255),
    accent: c(255, 255, 85),
    border: c(255, 255, 255),
    border_focus: c(85, 255, 255),
    sel_bg: c(0, 170, 170),
    sel_fg: c(0, 0, 0),
    hover_bg: c(0, 0, 220),
    button_bg: c(0, 170, 0),
    button_fg: c(0, 0, 0),
    input_bg: c(0, 0, 110),
    ok: c(85, 255, 85),
    warn: c(255, 255, 85),
    error: c(255, 85, 85),
};

pub const AMBER: Palette = Palette {
    name: "amber",
    bg: c(20, 12, 0),
    fg: c(255, 176, 0),
    dim: c(150, 100, 0),
    accent: c(255, 210, 90),
    border: c(200, 135, 0),
    border_focus: c(255, 210, 90),
    sel_bg: c(255, 176, 0),
    sel_fg: c(20, 12, 0),
    hover_bg: c(60, 38, 0),
    button_bg: c(90, 58, 0),
    button_fg: c(255, 200, 60),
    input_bg: c(40, 25, 0),
    ok: c(255, 210, 90),
    warn: c(255, 140, 0),
    error: c(255, 90, 40),
};

pub const GREEN_PHOSPHOR: Palette = Palette {
    name: "green_phosphor",
    bg: c(0, 16, 0),
    fg: c(51, 255, 51),
    dim: c(20, 130, 20),
    accent: c(170, 255, 170),
    border: c(40, 200, 40),
    border_focus: c(170, 255, 170),
    sel_bg: c(51, 255, 51),
    sel_fg: c(0, 16, 0),
    hover_bg: c(0, 50, 0),
    button_bg: c(0, 80, 0),
    button_fg: c(170, 255, 170),
    input_bg: c(0, 34, 0),
    ok: c(170, 255, 170),
    warn: c(220, 255, 80),
    error: c(255, 120, 80),
};

pub const ALL: [Palette; 4] = [MONO, DOS_BLUE, AMBER, GREEN_PHOSPHOR];

/// 검정 배경 · 고정폭 글꼴 · 1px 테두리 · 둥근 모서리 없음 · 반전 선택.
pub fn apply(ctx: &egui::Context, p: &Palette, font_px: f32) {
    let mut v = Visuals::dark();
    // override_text_color 는 쓰지 않는다. 쓰면 선택 항목 글자도 같은 색이 돼서 반전이 안 보인다.
    v.panel_fill = p.bg;
    v.window_fill = p.bg;
    v.extreme_bg_color = p.input_bg;
    v.faint_bg_color = p.hover_bg;
    v.code_bg_color = p.input_bg;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::ZERO;
    v.menu_corner_radius = CornerRadius::ZERO;
    v.window_shadow = egui::epaint::Shadow::NONE;
    v.popup_shadow = egui::epaint::Shadow::NONE;
    v.selection.bg_fill = p.sel_bg;
    v.selection.stroke = Stroke::new(1.0, p.sel_fg);
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.error;

    for (w, bg, stroke) in [
        (&mut v.widgets.noninteractive, p.bg, p.border),
        (&mut v.widgets.inactive, p.button_bg, p.border),
        (&mut v.widgets.hovered, p.hover_bg, p.border_focus),
        (&mut v.widgets.active, p.hover_bg, p.border_focus),
        (&mut v.widgets.open, p.hover_bg, p.border_focus),
    ] {
        w.bg_fill = bg;
        w.weak_bg_fill = bg;
        w.bg_stroke = Stroke::new(1.0, stroke);
        w.corner_radius = CornerRadius::ZERO;
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.fg);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.button_fg);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.accent);
    // egui 는 active 의 글자색을 strong 글자색으로도 쓴다. 그래서 반전하지 않고 accent 로 둔다.
    v.widgets.active.fg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.open.fg_stroke = Stroke::new(1.0, p.accent);

    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        for (ts, scale) in [
            (TextStyle::Small, 0.85),
            (TextStyle::Body, 1.0),
            (TextStyle::Button, 1.0),
            (TextStyle::Monospace, 1.0),
            (TextStyle::Heading, 1.2),
        ] {
            s.text_styles.insert(ts, FontId::new(font_px * scale, FontFamily::Monospace));
        }
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(8.0, 3.0);
        s.spacing.interact_size.y = 22.0;
    });
}

/// 패널 안쪽 여백. egui 기본(가로 8 · 세로 2)은 레트로 테두리와 붙어 답답해 보인다.
const PANEL_MARGIN: egui::Margin = egui::Margin::symmetric(12, 8);

/// 모든 패널이 쓰는 틀. 배경은 `apply` 에서 정한 `panel_fill`.
pub fn panel_frame(style: &egui::Style) -> egui::Frame {
    egui::Frame::new().inner_margin(PANEL_MARGIN).fill(style.visuals.panel_fill)
}

/// 고를 수 있는 글자 크기. 메뉴 View > Font size.
pub const FONT_SIZES: [f32; 7] = [12.0, 13.0, 14.0, 15.0, 16.0, 18.0, 20.0];

/// D2Coding 에서 글자를 줄인 `BaramCanMono`(OFL, `assets/fonts/README.md`)를 실행 파일에 넣고
/// 모든 글꼴 패밀리 맨 앞에 둔다. 한글은 영문 2칸 폭. egui 기본 글꼴(Hack 등)은 대체 글꼴로 남는다.
pub fn install_fonts(ctx: &egui::Context) {
    const NAME: &str = "baram-can-mono";
    let mut f = egui::FontDefinitions::default();
    f.font_data.insert(
        NAME.into(),
        Arc::new(egui::FontData::from_static(include_bytes!("../assets/fonts/BaramCanMono-Regular.ttf"))),
    );
    for fam in [FontFamily::Monospace, FontFamily::Proportional] {
        f.families.entry(fam).or_default().insert(0, NAME.into());
    }
    ctx.set_fonts(f);
}

/// 메뉴 막대의 항목(File, Device ...). 평소에는 글자만, 가리키거나 열리면 반전.
pub fn menu_bar_style(s: &mut Style) {
    egui::menu::menu_style(s);
    invert_hover(s);
    s.spacing.button_padding = egui::vec2(8.0, 3.0);
}

/// 펼친 메뉴 안의 항목. 줄 간격을 넉넉히 두고, 가리킨 줄은 반전.
pub fn menu_style(s: &mut Style) {
    egui::menu::menu_style(s);
    invert_hover(s);
    s.spacing.button_padding = egui::vec2(12.0, 4.0);
    s.spacing.item_spacing.y = 2.0;
}

/// baram-term 처럼 가리킨 항목을 선택색(밝은 바탕 · 어두운 글자)으로 뒤집는다.
/// 메뉴 안에서만 쓴다: active 글자색이 strong 글자색도 되므로 화면 전체에 쓰면 제목이 안 보인다.
fn invert_hover(s: &mut Style) {
    let bg = s.visuals.selection.bg_fill;
    let fg = s.visuals.selection.stroke.color;
    let w = &mut s.visuals.widgets;
    for w in [&mut w.hovered, &mut w.active, &mut w.open] {
        w.bg_fill = bg;
        w.weak_bg_fill = bg;
        w.bg_stroke = Stroke::NONE;
        w.fg_stroke = Stroke::new(1.0, fg);
    }
}

/// 구역 제목. 선택색으로 뒤집은 가로 막대에 대문자로 쓴다 (DOS 화면의 창 제목 줄처럼).
/// 일반 글자와 굵기 차이가 없는 고정폭 글꼴이라 `heading()` 만으로는 구역이 잘 안 보인다.
pub fn section(ui: &mut egui::Ui, title: &str) {
    let bg = ui.visuals().selection.bg_fill;
    let fg = ui.visuals().selection.stroke.color;
    let font = TextStyle::Body.resolve(ui.style());
    let h = ui.text_style_height(&TextStyle::Body) + 6.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, bg);
    let pos = rect.left_center() + egui::vec2(6.0, 0.0);
    ui.painter().text(pos, egui::Align2::LEFT_CENTER, title.to_uppercase(), font, fg);
}
