//! 레트로 테마: 어두운 것(Dark)과 밝은 것(Light) 두 가지.
//!
//! 오래 봐도 눈이 덜 피곤하게 정한 규칙 (2026-11-29):
//! - 완전한 검정 · 순백을 쓰지 않는다. 글자 대비는 10 : 1 안팎 (너무 높으면 글자가 번져 보인다).
//! - 영역은 선이 아니라 바탕 명도로 나눈다 (가장자리 패널은 조금 어둡게, 가운데는 조금 밝게). 선은 흐리게.
//! - 큰 밝은 면을 만들지 않는다. 구역 제목은 바탕보다 조금 밝은 막대 + 왼쪽 강조선(`section`),
//!   선택 · 메뉴 가리키기는 흰 반전 대신 짙은 청회색.
//! - 상태 색 네 가지: ok(초록) · info(청록) · warn(노랑) · error(빨강). 채도를 조금 낮췄다.
//! - 모양은 레트로 그대로: 고정폭 글꼴, 각진 모서리, 1px 테두리, 항목 이름은 흐린 대문자(`field`).
//!
//! 이 파일만 고치면 모양이 바뀌게 유지한다. 화면 코드는 색 값을 직접 쓰지 않고 `tone` 으로 받는다.

use std::sync::Arc;

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, RichText, Stroke, Style, TextStyle, Visuals};

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    /// 설정에 저장하는 이름.
    pub name: &'static str,
    /// egui 기본값(Visuals::dark / light)을 고를 때 쓴다.
    pub dark: bool,
    /// 가운데(기록 표) 바탕.
    pub bg: Color32,
    /// 가장자리 패널(메뉴 · 왼쪽 · 아래 · 상태 줄) 바탕. 팝업 · 메뉴도.
    pub panel_bg: Color32,
    /// 표 줄무늬.
    pub stripe: Color32,
    pub input_bg: Color32,
    pub hover_bg: Color32,
    pub fg: Color32,
    pub dim: Color32,
    /// 제목 · 표 머리 글자.
    pub head: Color32,
    /// 구역 제목 막대 바탕.
    pub head_bg: Color32,
    /// 구분선 · 패널 경계 (가장 흐린 선).
    pub line: Color32,
    /// 버튼 · 입력 칸 테두리.
    pub border: Color32,
    /// 가리킨 위젯 테두리.
    pub border_hover: Color32,
    pub sel_bg: Color32,
    pub sel_fg: Color32,
    pub ok: Color32,
    pub info: Color32,
    pub warn: Color32,
    pub error: Color32,
}

const fn c(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// 짙은 회색 바탕. 본문 글자 대비 약 10.4 : 1 (예전 검정 바탕은 12.6 : 1), 흐린 글자 4.5 : 1.
pub const DARK: Palette = Palette {
    name: "dark",
    dark: true,
    bg: c(30, 30, 30),
    panel_bg: c(24, 24, 24),
    stripe: c(36, 36, 37),
    input_bg: c(20, 20, 20),
    hover_bg: c(44, 46, 48),
    fg: c(204, 204, 204),
    dim: c(128, 128, 128),
    head: c(224, 224, 224),
    head_bg: c(44, 44, 46),
    line: c(52, 52, 52),
    border: c(80, 80, 82),
    border_hover: c(140, 140, 140),
    sel_bg: c(38, 79, 120),
    sel_fg: c(235, 235, 235),
    ok: c(80, 200, 140),
    info: c(100, 180, 230),
    warn: c(220, 190, 100),
    error: c(240, 110, 110),
};

/// 종이색 바탕. 순백을 피하고 선은 흐리게. 본문 글자 대비 약 10.7 : 1, 흐린 글자 4.8 : 1.
pub const LIGHT: Palette = Palette {
    name: "light",
    dark: false,
    bg: c(248, 248, 246),
    panel_bg: c(238, 238, 234),
    stripe: c(240, 240, 237),
    input_bg: c(253, 253, 251),
    hover_bg: c(226, 228, 230),
    fg: c(58, 58, 58),
    dim: c(104, 104, 100),
    head: c(28, 28, 28),
    // 무채색 회색 띠는 밝은 바탕에서 '흐려진(비활성) 곳' 처럼 보여서, 선택색 계열의 옅은 청회색.
    head_bg: c(218, 227, 238),
    line: c(212, 212, 207),
    border: c(170, 170, 165),
    border_hover: c(100, 100, 96),
    sel_bg: c(200, 220, 240),
    sel_fg: c(20, 20, 20),
    ok: c(0, 125, 70),
    info: c(0, 100, 160),
    warn: c(150, 95, 0),
    error: c(190, 30, 30),
};

pub const ALL: [Palette; 2] = [DARK, LIGHT];

/// 이름으로 찾는다. 모르는 이름(예전 설정의 mono · amber 등)은 `DARK`.
pub fn by_name(name: &str) -> Palette {
    ALL.iter().find(|p| p.name == name).copied().unwrap_or(DARK)
}

fn pal_id() -> egui::Id {
    egui::Id::unique("baram-can-studio/palette")
}

/// 지금 쓰는 팔레트. `apply` 가 egui 메모리에 넣어 둔다.
pub fn pal(ui: &egui::Ui) -> Palette {
    ui.ctx().data(|d| d.get_temp::<Palette>(pal_id())).unwrap_or(DARK)
}

/// 글자 색의 뜻. 화면 코드는 색 값 대신 이것을 쓴다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Dim,
    /// 제목 · 표 머리. 보통 글자보다 밝게(Light 에서는 진하게).
    Head,
    Ok,
    Info,
    Warn,
    Err,
}

pub fn tone(ui: &egui::Ui, t: Tone) -> Color32 {
    let p = pal(ui);
    match t {
        Tone::Normal => p.fg,
        Tone::Dim => p.dim,
        Tone::Head => p.head,
        Tone::Ok => p.ok,
        Tone::Info => p.info,
        Tone::Warn => p.warn,
        Tone::Err => p.error,
    }
}

/// 색을 입힌 글자.
pub fn text(ui: &egui::Ui, s: impl Into<String>, t: Tone) -> RichText {
    RichText::new(s).color(tone(ui, t))
}

pub fn apply(ctx: &egui::Context, p: &Palette, font_px: f32) {
    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    // override_text_color 는 쓰지 않는다. 쓰면 선택 항목 글자도 같은 색이 돼서 선택이 안 보인다.
    v.panel_fill = p.panel_bg;
    v.window_fill = p.panel_bg;
    v.extreme_bg_color = p.input_bg;
    v.faint_bg_color = p.stripe;
    v.code_bg_color = p.input_bg;
    v.weak_text_color = Some(p.dim);
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::ZERO;
    v.menu_corner_radius = CornerRadius::ZERO;
    v.window_shadow = egui::epaint::Shadow::NONE;
    v.popup_shadow = egui::epaint::Shadow::NONE;
    v.selection.bg_fill = p.sel_bg;
    v.selection.stroke = Stroke::new(1.0, p.sel_fg);
    v.hyperlink_color = p.info;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.error;

    // (상태, 바탕(체크 상자 안 등), 버튼 바탕, 테두리, 글자)
    // 버튼은 평소 바탕 없이 테두리만, 가리키면 조금 밝게, 누르는 동안 선택색.
    // egui 는 active 글자색을 `strong` 글자색으로도 쓴다. 화면 코드는 `ui.strong()` 대신 `Tone::Head`.
    let w = &mut v.widgets;
    for (w, bg, weak_bg, stroke, fg) in [
        (&mut w.noninteractive, p.panel_bg, p.panel_bg, p.line, p.fg),
        (&mut w.inactive, p.input_bg, Color32::TRANSPARENT, p.border, p.fg),
        (&mut w.hovered, p.hover_bg, p.hover_bg, p.border_hover, p.head),
        (&mut w.active, p.sel_bg, p.sel_bg, p.sel_bg, p.sel_fg),
        (&mut w.open, p.hover_bg, p.hover_bg, p.border_hover, p.head),
    ] {
        w.bg_fill = bg;
        w.weak_bg_fill = weak_bg;
        w.bg_stroke = Stroke::new(1.0, stroke);
        w.fg_stroke = Stroke::new(1.0, fg);
        w.corner_radius = CornerRadius::ZERO;
        w.expansion = 0.0;
    }

    // egui 는 OS 의 다크/라이트 설정마다 스타일을 따로 두고, 기본(ThemePreference::System)은 OS 를 따른다.
    // 현재 쪽에만 넣으면 실행 중에 OS 외관을 바꿨을 때 egui 기본 색으로 돌아간다.
    // 그래서 OS 를 따르지 않게 고정하고, 두 쪽 모두에 같은 스타일을 넣는다 — 어느 OS · 설정에서도 같은 화면.
    ctx.set_theme(if p.dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
    ctx.data_mut(|d| d.insert_temp(pal_id(), *p));
    ctx.all_styles_mut(|s| {
        s.visuals = v.clone();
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
        s.spacing.menu_margin = egui::Margin::same(MENU_MARGIN);
        s.spacing.interact_size.y = 22.0;
        // 스크롤바는 늘 보이게. egui 기본은 마우스를 올려야 나타나는 얇은 막대이고, solid 는 손잡이를
        // 입력칸 바탕색(= 스크롤바 바탕색)으로 칠해서 우리 테마에서는 눌러야 보였다.
        // 그래서 floating 방식을 쓰되 폭을 고정하고 자리를 차지하게(내용을 가리지 않게) 하고,
        // 손잡이는 글자색을 흐리게 (평소 · 가리킴 · 끄는 중 순으로 진해진다).
        let mut sc = egui::style::ScrollStyle::floating();
        sc.bar_width = 8.0;
        sc.floating_width = 8.0;
        sc.bar_inner_margin = 2.0;
        sc.bar_outer_margin = 0.0;
        sc.floating_allocated_width = 10.0;
        sc.foreground_color = true;
        sc.dormant_background_opacity = 0.6;
        sc.active_background_opacity = 0.8;
        sc.interact_background_opacity = 1.0;
        sc.dormant_handle_opacity = 0.3;
        sc.active_handle_opacity = 0.45;
        sc.interact_handle_opacity = 0.7;
        s.spacing.scroll = sc;
    });
}

/// 패널 안쪽 여백. egui 기본(가로 8 · 세로 2)은 레트로 테두리와 붙어 답답해 보인다.
const PANEL_MARGIN: egui::Margin = egui::Margin::symmetric(12, 8);

/// 가장자리 패널(메뉴 · 장치 줄 · 왼쪽 · 송신 · 로그 · 상태 줄)의 틀.
pub fn panel_frame(ui: &egui::Ui) -> egui::Frame {
    egui::Frame::new().inner_margin(PANEL_MARGIN).fill(pal(ui).panel_bg)
}

/// 가운데(기록 표)의 틀. 가장자리보다 조금 밝아서 선 없이도 영역이 나뉜다.
pub fn central_frame(ui: &egui::Ui) -> egui::Frame {
    egui::Frame::new().inner_margin(PANEL_MARGIN).fill(pal(ui).bg)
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

/// 메뉴 막대의 틀. 패널 틀보다 얇게 (메뉴 막대는 낮아야 덜 거슬린다).
pub fn bar_frame(ui: &egui::Ui) -> egui::Frame {
    egui::Frame::new().inner_margin(egui::Margin::symmetric(6, 3)).fill(pal(ui).panel_bg)
}

/// 메뉴 막대의 항목(File, Channel ...). 평소에는 글자만, 가리키면 선택색. 항목 사이는 한 글자 정도.
pub fn menu_bar_style(s: &mut Style) {
    egui::menu::menu_style(s);
    invert_hover(s);
    s.spacing.button_padding = egui::vec2(6.0, 2.0);
    s.spacing.item_spacing.x = 2.0;
}

/// 펼친 메뉴 안. 같은 묶음의 줄은 촘촘하게 붙이고(줄 사이 0), 묶음 사이는 `menu_sep` 이 띄운다.
pub fn menu_style(s: &mut Style) {
    egui::menu::menu_style(s);
    invert_hover(s);
    s.spacing.button_padding = egui::vec2(6.0, 3.0);
    s.spacing.item_spacing.y = 0.0;
    // 항목 이름과 단축키(⌘Enter 등) 사이를 두 글자쯤 띄운다.
    s.spacing.item_spacing.x = 16.0;
    s.spacing.menu_margin = egui::Margin::same(MENU_MARGIN);
}

/// 펼친 메뉴의 안쪽 여백. 작게 둬서 가리킨 줄의 막대가 테두리에 거의 붙게 한다 (떠 보이지 않게).
/// 메뉴 폭은 가장 긴 항목에 맞춰지고, 좌우 여백은 같다 (최소 폭을 두지 않는다).
const MENU_MARGIN: i8 = 2;

/// 펼친 메뉴 하나. `gutter` 면 모든 줄 앞에 표시 칸(두 칸)을 둔다.
///
/// 표시 칸은 그 메뉴에 체크 · 라디오 항목이 있을 때만 둔다 (baram-term 과 같은 규칙).
/// 체크가 없는 메뉴에서 빈 칸은 이유 없는 들여쓰기로 보이고, 체크가 있는 메뉴에서는 줄이 맞아야 한다.
/// egui 체크 상자 · 라디오 버튼을 메뉴에 그대로 넣으면 상자가 왼쪽으로 튀어나와 줄이 어긋나서 `√` 로 그린다.
#[derive(Debug, Clone, Copy)]
pub struct Menu {
    pub gutter: bool,
}

impl Menu {
    /// 보통 항목의 글자.
    pub fn item(&self, label: &str) -> String {
        if self.gutter {
            format!("  {label}")
        } else {
            label.to_string()
        }
    }

    fn marked(&self, on: bool, label: &str) -> String {
        debug_assert!(self.gutter, "체크 · 라디오 항목은 gutter 메뉴에만 둔다");
        format!("{} {label}", if on { "√" } else { " " })
    }

    /// 켜고 끄는 항목. 켜져 있으면 `√`. 눌러도 메뉴는 닫히지 않는다 (여러 개를 이어서 바꾸게).
    pub fn check(&self, ui: &mut egui::Ui, v: &mut bool, label: &str) -> egui::Response {
        let r = ui.button(self.marked(*v, label));
        if r.clicked() {
            *v = !*v;
            keep_menu_open(ui);
        }
        r
    }

    /// 여럿 중 하나를 고르는 항목. 골라져 있으면 `√`.
    pub fn radio<T: PartialEq>(&self, ui: &mut egui::Ui, cur: &mut T, val: T, label: &str) -> egui::Response {
        let r = ui.button(self.marked(*cur == val, label));
        if r.clicked() {
            *cur = val;
            keep_menu_open(ui);
        }
        r
    }

    /// 하위 메뉴 (Font size ▶ 등). 이름은 이 메뉴의 규칙을, 펼친 쪽은 `inner_gutter` 를 따른다.
    pub fn sub(&self, ui: &mut egui::Ui, title: &str, inner_gutter: bool, add: impl FnOnce(&mut egui::Ui, Menu)) {
        let r = ui.menu_button(self.item(title), |ui| add(ui, Menu { gutter: inner_gutter }));
        if r.response.clicked() {
            keep_menu_open(ui);
        }
    }
}

fn keep_id() -> egui::Id {
    egui::Id::unique("menu_keep_open")
}

/// 이번 누름은 메뉴를 닫지 않는다 (체크 · 라디오 · 하위 메뉴 이름).
fn keep_menu_open(ui: &egui::Ui) {
    ui.data_mut(|d| d.insert_temp(keep_id(), true));
}

/// 메뉴 막대의 메뉴 하나. 열려 있는 동안 이름을 선택색으로 칠해서 어느 메뉴가 열렸는지 보이게 한다
/// (egui 는 열린 메뉴 이름을 따로 표시하지 않는다). `force_open` 은 개발용 캡처에서 메뉴를 펼쳐 둘 때.
///
/// 닫기: egui 기본은 메뉴 안 어디를 눌러도 닫힌다. 여기서는 바깥을 누를 때만 닫히게 두고, 안에서 누른 것이
/// 체크 · 라디오 · 하위 메뉴 이름이 아니면(= 동작 항목) 직접 닫는다. 그래서 보기 메뉴에서 패널 여럿을 이어서 켜고 끈다.
pub fn menu_top(ui: &mut egui::Ui, title: &str, gutter: bool, force_open: bool, add: impl FnOnce(&mut egui::Ui, Menu)) {
    let config =
        egui::containers::menu::MenuConfig::find(ui).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let (response, inner) = egui::containers::menu::MenuButton::new(title).config(config).ui(ui, |ui| {
        add(ui, Menu { gutter });
        let keep = ui.data_mut(|d| d.remove_temp::<bool>(keep_id())).unwrap_or(false);
        let rect = ui.min_rect();
        let clicked_in =
            ui.input(|i| i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|p| rect.contains(p)));
        if clicked_in && !keep {
            ui.close();
        }
    });
    let r = egui::InnerResponse::new(inner.map(|i| i.inner), response);
    if force_open && r.inner.is_none() {
        egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&r.response));
        ui.ctx().request_repaint();
    }
    if r.inner.is_some() {
        let p = pal(ui);
        let font = TextStyle::Button.resolve(ui.style());
        ui.painter().rect_filled(r.response.rect, CornerRadius::ZERO, p.sel_bg);
        ui.painter().text(r.response.rect.center(), egui::Align2::CENTER_CENTER, title, font, p.sel_fg);
    }
}

/// 메뉴 안의 묶음 구분선. 메뉴 테두리 끝까지 긋는다.
/// 구역 안의 흐린 구분선 (옵션과 상태처럼 성격이 다른 줄 사이). 영역 구분은 바탕 명도로 하고, 이것은 가늘게만.
pub fn divider(ui: &mut egui::Ui) {
    ui.add(egui::Separator::default().spacing(10.0));
}

pub fn menu_sep(ui: &mut egui::Ui) {
    let m = f32::from(ui.spacing().menu_margin.left);
    ui.add(egui::Separator::default().spacing(9.0).grow(m));
}

/// 가리킨 메뉴 항목을 선택색으로 칠한다.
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

/// 작은 표(창 안의 규칙 표 등)의 머리 줄 바탕: 구역 제목 막대와 같은 색 (영역은 선 대신 바탕 명도로).
/// 줄무늬 색은 Light 에서 창 바탕과 거의 같아 보이지 않았다.
/// `slot` 은 표를 그리기 전에 `ui.painter().add(Shape::Noop)` 로 잡아 둔 자리, `rect` 는 머리 줄 영역.
pub fn table_head_bg(ui: &egui::Ui, slot: egui::layers::ShapeIdx, rect: egui::Rect) {
    ui.painter().set(slot, egui::Shape::rect_filled(rect, CornerRadius::ZERO, pal(ui).head_bg));
}

/// 구역 제목. 바탕보다 조금 밝은 막대에 대문자로 쓰고, 왼쪽에 강조선을 긋는다.
/// 일반 글자와 굵기 차이가 없는 고정폭 글꼴이라 `heading()` 만으로는 구역이 잘 안 보인다.
/// 예전엔 흰 반전 막대였는데, 어두운 화면에 큰 밝은 면이 생겨 눈이 피곤했다.
pub fn section(ui: &mut egui::Ui, title: &str) -> egui::Rect {
    let p = pal(ui);
    let font = TextStyle::Body.resolve(ui.style());
    let h = ui.text_style_height(&TextStyle::Body) + 6.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, p.head_bg);
    let mark = egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height()));
    painter.rect_filled(mark, CornerRadius::ZERO, p.info);
    let pos = rect.left_center() + egui::vec2(TEXT_INSET, 0.0);
    painter.text(pos, egui::Align2::LEFT_CENTER, title.to_uppercase(), font, p.head);
    rect
}

/// 구역 제목 + 오른쪽 끝에 누를 수 있는 알림 글자 (예: 트레이스에 기록 필터가 걸려 있음). 눌리면 true.
pub fn section_badge(ui: &mut egui::Ui, title: &str, badge: Option<(&str, Tone, &str)>) -> bool {
    let bar = section(ui, title);
    let Some((text, t, tip)) = badge else { return false };
    let font = TextStyle::Body.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, tone(ui, t));
    let pad = TEXT_INSET * 2.0;
    let r = egui::Rect::from_min_max(
        egui::pos2(bar.right() - galley.size().x - pad * 2.0, bar.top()),
        egui::pos2(bar.right(), bar.bottom()),
    );
    let resp = ui.interact(r, ui.scope_id().with(("section_badge", title)), egui::Sense::click()).on_hover_text(tip);
    let pos = egui::pos2(r.left() + pad, bar.center().y - galley.size().y / 2.0);
    ui.painter().galley(pos, galley, tone(ui, t));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// 구역 제목 막대 오른쪽 끝의 작은 아이콘 단추 모양.
#[derive(Clone, Copy)]
pub enum BarIcon {
    /// 별도 창으로 떼기: 겹친 창 두 개.
    Detach,
    /// 메인 화면에 붙이기: 큰 창 안으로 들어가는 작은 창.
    Dock,
    /// 닫기 (패널 숨기기): ×.
    Close,
}

/// 구역 제목 + 오른쪽 끝 아이콘 단추들 (예: 그래프 떼기 · 붙이기, 닫기). 오른쪽부터 `icons` 의 순서로 놓는다.
/// 눌린 아이콘의 번호. 아이콘은 선으로 그린다 (글꼴에 맞는 기호가 없을 수 있어서).
pub fn section_with_icons(ui: &mut egui::Ui, title: &str, icons: &[(BarIcon, &str)]) -> Option<usize> {
    let bar = section(ui, title);
    let p = pal(ui);
    let h = bar.height();
    let mut hit = None;
    for (k, (icon, tip)) in icons.iter().enumerate() {
        // 막대 오른쪽 끝부터 (막대 높이의 정사각형)
        let btn = egui::Rect::from_min_size(egui::pos2(bar.right() - h * (k + 1) as f32, bar.top()), egui::vec2(h, h));
        let resp =
            ui.interact(btn, ui.scope_id().with(("bar_icon", title, k)), egui::Sense::click()).on_hover_text(*tip);
        if resp.clicked() {
            hit = Some(k);
        }
        paint_icon(ui.painter(), btn, *icon, resp.hovered(), &p);
    }
    hit
}

/// 아이콘 단추 하나를 선으로 그린다 (가리키면 바탕 · 진한 선).
fn paint_icon(painter: &egui::Painter, btn: egui::Rect, icon: BarIcon, hovered: bool, p: &Palette) {
    let h = btn.height();
    {
        if hovered {
            painter.rect_filled(btn, CornerRadius::ZERO, p.hover_bg);
        }
        let col = if hovered { p.head } else { p.dim };
        let stroke = Stroke::new(1.2, col);
        let c = btn.center();
        let u = h * 0.16;
        match icon {
            BarIcon::Detach => {
                // 뒤 창 (위 오른쪽) 과 앞 창 (아래 왼쪽)
                let back = egui::Rect::from_min_size(c + egui::vec2(-u, -2.0 * u), egui::vec2(3.0 * u, 2.4 * u));
                let front = egui::Rect::from_min_size(c + egui::vec2(-2.0 * u, -0.6 * u), egui::vec2(3.0 * u, 2.4 * u));
                painter.rect_stroke(back, CornerRadius::ZERO, stroke, egui::StrokeKind::Middle);
                painter.rect_filled(front, CornerRadius::ZERO, if hovered { p.hover_bg } else { p.head_bg });
                painter.rect_stroke(front, CornerRadius::ZERO, stroke, egui::StrokeKind::Middle);
            }
            BarIcon::Dock => {
                // 큰 창과, 그 아래쪽에 붙은 채운 띠 (패널로 들어간 모양)
                let outer = egui::Rect::from_center_size(c, egui::vec2(4.4 * u, 3.6 * u));
                painter.rect_stroke(outer, CornerRadius::ZERO, stroke, egui::StrokeKind::Middle);
                let band =
                    egui::Rect::from_min_max(egui::pos2(outer.left(), outer.bottom() - 1.4 * u), outer.right_bottom());
                painter.rect_filled(band, CornerRadius::ZERO, col);
            }
            BarIcon::Close => {
                let d = 1.6 * u;
                painter.line_segment([c + egui::vec2(-d, -d), c + egui::vec2(d, d)], stroke);
                painter.line_segment([c + egui::vec2(-d, d), c + egui::vec2(d, -d)], stroke);
            }
        }
    }
}

/// 구역 제목 + 오른쪽 끝 × (패널 숨기기). 눌렸으면 true. 다시 켜는 곳은 보기 메뉴.
pub fn section_closable(ui: &mut egui::Ui, title: &str, tip: &str) -> bool {
    section_with_icons(ui, title, &[(BarIcon::Close, tip)]).is_some()
}

/// 상자 없는 글자(표 · 로그 · 안내 · 항목 이름 · 구역 제목)가 시작하는 위치.
/// 버튼 글자가 테두리 안쪽 여백(`button_padding.x`)만큼 들어가 있으므로 같은 만큼 들인다.
/// 상자(버튼 · 입력 칸 · 체크 상자)의 테두리는 패널 가장자리에 그대로 둔다.
/// 이걸 안 하면 상자 없는 글자가 버튼 글자보다 왼쪽에서 시작해 쏠려 보인다.
pub const TEXT_INSET: f32 = 8.0;

/// 상자 없는 글자 묶음을 `TEXT_INSET` 만큼 들여서 그린다.
pub fn inset<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let m = egui::Margin { left: TEXT_INSET as i8, ..Default::default() };
    egui::Frame::new().inner_margin(m).show(ui, add).inner
}

/// 오목한 칸 (릴리스 노트처럼 긴 읽을거리를 묶을 때): 입력 칸 바탕 · 가장 흐린 테두리.
pub fn well<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let p = pal(ui);
    egui::Frame::new().fill(p.input_bg).stroke(Stroke::new(1.0, p.line)).inner_margin(6.0).show(ui, add).inner
}

/// 항목 이름 칸의 폭 (글자 수).
const FIELD_CHARS: f32 = 8.0;

/// 항목 이름. 흐린 대문자를 같은 폭으로 왼쪽 정렬해서, 값 칸들이 한 줄로 맞는다.
pub fn field(ui: &mut egui::Ui, name: &str) {
    let font = TextStyle::Body.resolve(ui.style());
    let cw = ui.ctx().fonts_mut(|f| f.glyph_width(&font, 'M'));
    let galley = ui.painter().layout_no_wrap(name.to_uppercase(), font, tone(ui, Tone::Dim));
    // 기본 폭은 글자 FIELD_CHARS 칸. 한글처럼 넓은 글자로 더 길면 글자만큼 (Grid 안이면 열 전체가 같이 넓어진다)
    let w = (TEXT_INSET + cw * FIELD_CHARS).max(TEXT_INSET + galley.size().x) + 8.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, ui.spacing().interact_size.y), egui::Sense::hover());
    let pos = rect.left_center() + egui::vec2(TEXT_INSET, -galley.size().y / 2.0);
    ui.painter().galley(pos, galley, tone(ui, Tone::Dim));
}

/// 표 머리 · 소제목 글자.
pub fn head(ui: &mut egui::Ui, s: &str) {
    ui.label(text(ui, s, Tone::Head));
}

/// 상태 줄 구분선 `│`.
pub fn sep(ui: &mut egui::Ui) {
    ui.label(text(ui, "│", Tone::Dim));
}

/// 상태 점. 살아 있으면 ●, 아니면 ○.
pub fn dot(ui: &mut egui::Ui, on: bool, t: Tone) {
    ui.label(text(ui, if on { "●" } else { "○" }, t));
}

/// 대화상자 (정보 · 오류 · 확인 등 모든 창이 쓰는 틀). baram-term 처럼 터미널 창 모양:
///
/// ```text
///  ┌─┤ About baram-can-studio ├──────────┐
///  │                                     │
///  │  내용                               │
///  │                                     │
///  │             [ Close ]               │
///  └─────────────────────────────────────┘
/// ```
///
/// - 제목은 위 테두리 안에 (egui 제목 줄 · × 단추 없음). 뒤 화면은 어둡게 (모달).
/// - 닫기: 아래 가운데 단추(기본 단추라 두꺼운 테두리), Enter, Esc, 창 밖 누르기.
/// - 테두리는 순백이 아니라 밝은 회색 (눈 피로 규칙). 글자는 줄바꿈하지 않는다 (창이 글에 맞춰 넓어진다).
pub fn dialog(ctx: &egui::Context, title: &str, open: &mut bool, close_label: &str, add: impl FnOnce(&mut egui::Ui)) {
    if !*open {
        return;
    }
    let p = ctx.data(|d| d.get_temp::<Palette>(pal_id())).unwrap_or(DARK);
    let backdrop = Color32::from_black_alpha(if p.dark { 150 } else { 70 });
    let mut close = false;
    // Modal 의 틀은 끄고 안에서 직접 그린다: 응답의 rect 가 화면 전체라 틀 위치를 알 수 없어서.
    let resp = egui::Modal::new(egui::Id::unique(("dialog", title)))
        .frame(egui::Frame::NONE)
        .backdrop_color(backdrop)
        .show(ctx, |ui| {
            let frame = egui::Frame::new().fill(p.panel_bg).inner_margin(egui::Margin {
                left: 28,
                right: 28,
                top: 34,
                bottom: 24,
            });
            let r = frame.show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                let font = TextStyle::Body.resolve(ui.style());
                let cw = ui.ctx().fonts_mut(|f| f.glyph_width(&font, 'M'));
                ui.set_min_width(cw * 34.0);
                ui.add_space(6.0);
                add(ui);
                ui.add_space(18.0);
                ui.vertical_centered(|ui| {
                    let b = egui::Button::new(close_label)
                        .stroke(Stroke::new(2.0, p.head))
                        .min_size(egui::vec2(cw * 9.0, ui.spacing().interact_size.y + 4.0));
                    if ui.add(b).clicked() {
                        close = true;
                    }
                });
            });
            titled_border(ui.painter(), r.response.rect, title, &p, ui.style());
        });
    if close || resp.should_close() || ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
        *open = false;
    }
}

/// 창 테두리와 위 테두리에 박힌 제목 (─┤ 제목 ├─). 대화상자 · 편집기 창이 같이 쓴다.
/// 테두리는 창 가장자리에서 조금 들여 긋는다. 위쪽은 제목 글자 높이의 반만큼 들여서
/// 제목의 위 절반도 창 바탕 위에 오게 한다 (창 밖으로 튀어나오면 뒤 화면 글자와 겹치거나 탭처럼 보인다).
fn titled_border(painter: &egui::Painter, outer: egui::Rect, title: &str, p: &Palette, style: &Style) {
    let line = Stroke::new(1.0, p.border_hover);
    let font = TextStyle::Body.resolve(style);
    let galley = painter.layout_no_wrap(title.to_string(), font, p.head);
    let h = galley.size().y;
    let rect = egui::Rect::from_min_max(outer.min + egui::vec2(6.0, h / 2.0 + 4.0), outer.max - egui::vec2(6.0, 6.0));
    painter.rect_stroke(rect, CornerRadius::ZERO, line, egui::StrokeKind::Inside);
    let (pad, x0, y) = (8.0, rect.left() + 14.0, rect.top() + 0.5);
    let w = galley.size().x + pad * 2.0;
    painter.rect_filled(
        egui::Rect::from_min_size(egui::pos2(x0, y - h / 2.0), egui::vec2(w, h)),
        CornerRadius::ZERO,
        p.panel_bg,
    );
    for x in [x0, x0 + w] {
        painter.line_segment([egui::pos2(x, y - h / 2.0 + 3.0), egui::pos2(x, y + h / 2.0 - 3.0)], line);
    }
    painter.galley(egui::pos2(x0 + pad, y - h / 2.0), galley, p.head);
}

/// 창 오른쪽 위 테두리의 × 칸 자리 (제목 표시 `─┤ 제목 ├─` 와 같은 높이 · 모양).
fn close_tag_rect(painter: &egui::Painter, outer: egui::Rect, style: &Style, p: &Palette) -> egui::Rect {
    let font = TextStyle::Body.resolve(style);
    let h = painter.layout_no_wrap("×".into(), font, p.head).size().y;
    let w = h + 12.0;
    let line_y = outer.top() + h / 2.0 + 4.0 + 0.5;
    let x1 = outer.right() - 6.0 - 14.0;
    egui::Rect::from_min_max(egui::pos2(x1 - w, line_y - h / 2.0), egui::pos2(x1, line_y + h / 2.0))
}

/// × 칸: │×│, 가리키면 바탕이 밝아지고 × 가 빨강.
fn close_tag_paint(painter: &egui::Painter, rect: egui::Rect, hovered: bool, style: &Style, p: &Palette) {
    let font = TextStyle::Body.resolve(style);
    let line = Stroke::new(1.0, p.border_hover);
    painter.rect_filled(rect, CornerRadius::ZERO, if hovered { p.hover_bg } else { p.panel_bg });
    for x in [rect.left(), rect.right()] {
        painter.line_segment([egui::pos2(x, rect.top() + 3.0), egui::pos2(x, rect.bottom() - 3.0)], line);
    }
    let col = if hovered { p.error } else { p.head };
    painter.text(rect.center(), egui::Align2::CENTER_CENTER, "×", font, col);
}

/// 움직이고 크기를 바꿀 수 있는 창 (모달 아님). 모양은 대화상자와 같다. Esc 로 닫힌다.
/// 처음에는 메뉴 막대 · 장치 줄 아래 왼쪽에 연다 (신호 편집기처럼 옆 화면과 같이 보는 창).
pub fn window(ctx: &egui::Context, title: &str, open: &mut bool, size: [f32; 2], add: impl FnOnce(&mut egui::Ui)) {
    window_at(ctx, title, open, size, None, [true, true], add);
}

/// `window` 와 같고 화면 가운데 위쪽에 연다 (펌웨어 업데이트처럼 그 일만 하는 창). 위치는 기억하지 않는다:
/// `place` 인 프레임(연 뒤 처음)에 가로 가운데 · 위 가장자리 자리로 옮긴다 (egui 가 저장해 둔 지난 위치와 상관없이).
/// 위 가장자리가 고정이라 높이가 바뀌면 아래쪽만 늘고 준다.
/// `resizable` 의 [가로, 세로] 중 끌 수 없는 쪽은 내용 크기에 맞는다 (예: [true, false] = 폭만 끌고 높이는 내용대로).
pub fn window_centered(
    ctx: &egui::Context,
    title: &str,
    open: &mut bool,
    size: [f32; 2],
    place: bool,
    resizable: [bool; 2],
    add: impl FnOnce(&mut egui::Ui),
) {
    window_at(ctx, title, open, size, Some(place), resizable, add);
}

fn window_at(
    ctx: &egui::Context,
    title: &str,
    open: &mut bool,
    size: [f32; 2],
    // Some 이면 가운데 위쪽 창, Some(true) 인 프레임에 그 자리로 옮긴다
    center: Option<bool>,
    resizable: [bool; 2],
    add: impl FnOnce(&mut egui::Ui),
) {
    if !*open {
        return;
    }
    // 처음 크기는 화면 안에 들어오게 (작은 창에서 아래가 넘쳤다)
    let screen = ctx.content_rect();
    let size = [size[0].min(screen.width() * 0.92), size[1].min(screen.height() * 0.86)];
    let p = ctx.data(|d| d.get_temp::<Palette>(pal_id())).unwrap_or(DARK);
    let frame =
        egui::Frame::new().fill(p.panel_bg).inner_margin(egui::Margin { left: 22, right: 22, top: 32, bottom: 18 });
    let r = egui::Window::new(title)
        .id(egui::Id::unique(("window", title)))
        .title_bar(false)
        .frame(frame)
        .resizable(resizable)
        .default_size(size);
    let r = if let Some(place) = center {
        // 가로는 가운데, 위 가장자리는 화면 위에서 조금 아래: 높이가 바뀌면 아래쪽만 줄고 는다
        // (가운데 기준이면 높이가 바뀔 때 위 가장자리도 움직였다)
        let top = screen.top() + (screen.height() * 0.14).max(60.0);
        let r = r.pivot(egui::Align2::CENTER_TOP).default_pos([screen.center().x, top]);
        if place {
            r.current_pos([screen.center().x, top])
        } else {
            r
        }
    } else {
        // 메뉴 막대 · 장치 줄을 가리지 않게 그 아래에서 연다
        r.default_pos([60.0, 100.0])
    };
    let r = r.show(ctx, |ui| add(ui));
    if let Some(r) = r {
        let painter = ctx.layer_painter(r.response.layer_id);
        let style = ctx.global_style();
        titled_border(&painter, r.response.rect, title, &p, &style);
        if r.response.contains_pointer() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            *open = false;
        }
        // 닫기: 오른쪽 위 테두리에 제목 표시와 같은 모양의 × 칸 (창 위에 얹은 작은 영역이라 눌린다)
        let tag = close_tag_rect(&painter, r.response.rect, &style, &p);
        let area = egui::Area::new(egui::Id::unique(("window_close", title)))
            .order(egui::Order::Foreground)
            .fixed_pos(tag.min)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(tag.size(), egui::Sense::click());
                close_tag_paint(ui.painter(), rect, resp.hovered(), ui.style(), &p);
                resp
            });
        if area.inner.clicked() {
            *open = false;
        }
    }
}

/// 여러 값을 구분하는 색 (그래프 선 · 비트 배치도). baram-term retro-ui 의 시리즈 색을 조금 누그러뜨린 것.
pub fn series(ui: &egui::Ui, i: usize) -> Color32 {
    const DARK_S: [Color32; 8] = [
        c(80, 200, 140),
        c(100, 180, 230),
        c(220, 190, 100),
        c(220, 130, 210),
        c(240, 130, 110),
        c(170, 170, 240),
        c(120, 215, 215),
        c(200, 200, 200),
    ];
    const LIGHT_S: [Color32; 8] = [
        c(0, 125, 70),
        c(0, 100, 160),
        c(150, 100, 0),
        c(150, 40, 140),
        c(190, 50, 30),
        c(80, 80, 180),
        c(0, 120, 120),
        c(90, 90, 90),
    ];
    let s = if pal(ui).dark { DARK_S } else { LIGHT_S };
    s[i % s.len()]
}

/// 글자가 바뀌는 버튼 (Pause ↔ Resume 같은). 가장 긴 글자의 폭으로 고정해서 바뀔 때 옆 것들이 밀리지 않게.
pub fn fixed_button(ui: &mut egui::Ui, text: &str, all: &[&str]) -> egui::Response {
    let w = all
        .iter()
        .chain(std::iter::once(&text))
        .map(|s| {
            egui::WidgetText::from(*s)
                .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button)
                .size()
                .x
        })
        .fold(0.0, f32::max);
    let pad = ui.spacing().button_padding.x * 2.0;
    ui.add(egui::Button::new(text).min_size(egui::vec2(w + pad, 0.0)))
}

/// 지우는 단추 (Remove 등): `fixed_button` 과 같되 가리키면 글자가 Err 색. 평소에는 조용하고, 누르기 직전에만
/// 지우는 동작이라는 걸 알린다. 가리킴은 지난 화면 값을 쓴다 (그리기 전에는 단추 자리를 모르니까).
pub fn remove_button(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    text_s: &str,
    all: &[&str],
) -> egui::Response {
    let id = ui.scope_id().with(("remove_button", salt));
    let hot = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let w = all
        .iter()
        .chain(std::iter::once(&text_s))
        .map(|s| {
            egui::WidgetText::from(*s)
                .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button)
                .size()
                .x
        })
        .fold(0.0, f32::max);
    let pad = ui.spacing().button_padding.x * 2.0;
    let label = if hot { text(ui, text_s, Tone::Err) } else { RichText::new(text_s) };
    let r = ui.add(egui::Button::new(label).min_size(egui::vec2(w + pad, 0.0)));
    if r.hovered() != hot {
        ui.data_mut(|d| d.insert_temp(id, r.hovered()));
        ui.ctx().request_repaint();
    }
    r
}

/// 글자 크기 배율 (기본 14 px = 1). 고정 폭(표 열 · 패널 최소)을 글자 크기에 맞출 때.
pub fn zoom(ui: &egui::Ui) -> f32 {
    egui::TextStyle::Body.resolve(ui.style()).size / 14.0
}
