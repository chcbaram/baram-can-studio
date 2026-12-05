//! 펌웨어 업데이트 창 (규격 `docs/15-device-protocol.md` 7 절).
//!
//! 장치 칸의 `Update...` 나 채널 메뉴에서 연다. 파일을 고르면 판 정보 · 모델 · 크기를 먼저 보고,
//! 업데이트는 그 채널의 작업 스레드가 한다 (`Job::FwUpdate`, 화면은 기다리지 않는다).
//! 보드가 받아 둔 이미지를 검사한 뒤 다시 시작해 바꿔 끼우면 연결이 끊기고, 자동 다시 연결로 붙으면
//! 보드의 판이 파일의 판과 같은지 보고 끝낸다.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use baram_can_core::fmt;
use baram_can_proto::boot::{self, FirmVer, ImageError};
use eframe::egui;

use super::{App, ChState};
use crate::backend::{ChId, FwStep, Job, Lvl};
use crate::release::{self, Release};
use crate::theme::{self, Tone};

/// 보드가 다시 시작해 다시 붙을 때까지 기다리는 시간 (내부 플래시에 바꿔 끼우는 데 1 ~ 2 s).
const INSTALL_WAIT: Duration = Duration::from_secs(30);
/// 창 폭 (점, 사용자가 끌어 바꿀 수 있다). 높이는 내용대로 (노트 칸은 높이가 정해져 있다).
const FW_WIN_W: f32 = 660.0;
const FW_WIN_H: f32 = 300.0;
/// 릴리스 노트 칸 높이 (줄). 길면 칸 안에서 스크롤, 아주 길면 GitHub 페이지로.
const FW_NOTES_LINES: f32 = 10.0;
/// 이보다 좁게는 못 줄인다 (글자 칸): 한국어 안내 줄 · 파일 이름.
const FW_MIN_CHARS: f32 = 50.0;

/// 올릴 이미지: 고른 파일이나 받은 릴리스.
#[derive(Clone)]
struct FwFile {
    /// 파일 이름 (보드에 FW_BEGIN 으로 보낸다).
    name: String,
    /// 가리키면 보이는 출처 (경로 또는 릴리스).
    from: String,
    /// 받은 릴리스의 태그 (고른 파일이면 None).
    tag: Option<String>,
    bytes: Arc<Vec<u8>>,
}

/// 받는 일의 상태 (스레드가 고친다).
enum Fetch<T> {
    Idle,
    Busy,
    Done(T),
    Failed(String),
}

/// 업데이트 창 (채널 하나).
pub(super) struct FwWin {
    pub ch: ChId,
    pub open: bool,
    file: Option<FwFile>,
    check: Option<Result<FirmVer, ImageError>>,
    /// 가져오기: 파일 (아니면 GitHub 릴리스). 이 보드의 저장소를 모르면 늘 파일.
    from_file: bool,
    /// 저장소 릴리스 목록 · 고른 것 · 받기.
    releases: Arc<Mutex<Fetch<Vec<Release>>>>,
    sel: usize,
    download: Arc<Mutex<Fetch<FwFile>>>,
    /// 받으면 바로 업데이트한다 (릴리스로 업데이트를 눌렀다).
    start_after: bool,
    /// 연 뒤 첫 프레임에 창을 가운데 위쪽 자리로 옮겼다 (위치를 기억하지 않는다).
    placed: bool,
    /// 릴리스 노트 칸 높이 (점). 창 아래 가장자리를 끌어 바꾼다 (열 때마다 처음 값).
    notes_h: Option<f32>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// 채널 하나의 업데이트 진행 (그동안 채널 상태는 UPDATING).
#[derive(Debug, Clone)]
pub(super) struct FwRun {
    pub step: FwStep,
    pub done: usize,
    pub total: usize,
    pub state: FwState,
    /// 파일의 판 · 업데이트 전 보드의 판.
    pub to: String,
    pub from: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum FwState {
    /// 보내는 중.
    Sending,
    /// 보드가 받아 두고 다시 시작했다. 다시 붙기를 기다린다 (이때까지).
    Installing(Instant),
    Done,
    Failed(String),
}

impl FwRun {
    /// 아직 끝나지 않았다 (채널을 건드리지 않는다).
    pub fn busy(&self) -> bool {
        matches!(self.state, FwState::Sending | FwState::Installing(_))
    }
}

impl App {
    /// 업데이트 창을 연다.
    pub(super) fn open_fw(&mut self, id: ChId) {
        self.fw = Some(FwWin {
            ch: id,
            open: true,
            file: None,
            check: None,
            // 지난번 고른 가져오기 (인터넷이 없는 곳이면 파일로 남아 있다)
            from_file: self.s.fw_from_file || release::repo_for(&self.fw_limits(id).0).is_none(),
            releases: Arc::new(Mutex::new(Fetch::Idle)),
            sel: 0,
            download: Arc::new(Mutex::new(Fetch::Idle)),
            start_after: false,
            placed: false,
            notes_h: None,
        });
    }

    /// 이 보드의 모델 · 이미지 최대 크기 (판 1 보드는 원본 stm32g4-fdcan 값).
    fn fw_limits(&self, id: ChId) -> (String, u32) {
        match self.ch(id).and_then(|c| c.info.as_ref()) {
            Some(i) if i.fw_max > 0 => (i.model_str().to_string(), i.fw_max),
            _ => (boot::V1_MODEL.to_string(), boot::V1_FW_MAX),
        }
    }

    /// 파일을 읽어 맞는지 본다.
    pub(super) fn fw_load(&mut self, path: PathBuf) {
        match std::fs::read(&path) {
            Ok(img) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.fw_set(FwFile { name, from: path.display().to_string(), tag: None, bytes: Arc::new(img) });
            }
            Err(e) => self.logln(Lvl::Err, format!("firmware file {}: {e}", path.display())),
        }
    }

    /// 올릴 이미지를 정하고 검사한다 (고른 파일 · 받은 릴리스 같이).
    fn fw_set(&mut self, f: FwFile) {
        let Some(w) = &self.fw else { return };
        let (model, max) = self.fw_limits(w.ch);
        let check = boot::check_image(&f.bytes, &model, max);
        if let Some(w) = &mut self.fw {
            // 파일을 골랐으면 가져오기도 파일로
            if f.tag.is_none() {
                w.from_file = true;
            }
            w.check = Some(check);
            w.file = Some(f);
        }
    }

    /// 저장소 릴리스 목록을 받기 시작한다 (스레드).
    pub(super) fn fw_fetch_releases(&mut self, ctx: &egui::Context) {
        let Some(w) = &self.fw else { return };
        let (model, _) = self.fw_limits(w.ch);
        let Some(repo) = release::repo_for(&model) else { return };
        let (slot, ctx) = (w.releases.clone(), ctx.clone());
        *lock(&slot) = Fetch::Busy;
        std::thread::spawn(move || {
            let r = release::fetch(repo, &model);
            *lock(&slot) = match r {
                Ok(v) => Fetch::Done(v),
                Err(e) => Fetch::Failed(e),
            };
            ctx.request_repaint();
        });
    }

    /// 고른 릴리스의 펌웨어를 받는다 (스레드). 받으면 다음 프레임에 `fw_set`.
    fn fw_get_release(&mut self, ctx: &egui::Context, r: Release) {
        let Some(w) = &self.fw else { return };
        let Some(a) = r.asset else { return };
        let (slot, ctx) = (w.download.clone(), ctx.clone());
        *lock(&slot) = Fetch::Busy;
        std::thread::spawn(move || {
            let got = release::download(&a.url);
            *lock(&slot) = match got {
                Ok(b) => Fetch::Done(FwFile {
                    name: a.name.clone(),
                    from: format!("GitHub release {} · {}", r.tag, a.url),
                    tag: Some(r.tag.clone()),
                    bytes: Arc::new(b),
                }),
                Err(e) => Fetch::Failed(e),
            };
            ctx.request_repaint();
        });
    }

    fn fw_start(&mut self) {
        let Some(w) = &self.fw else { return };
        let (id, Some(file), Some(Ok(_))) = (w.ch, w.file.clone(), w.check) else { return };
        let _ = self.fw_begin(id, file.name, file.bytes);
    }

    /// 이미지를 검사하고 업데이트를 시작한다 (업데이트 창 · `ctl update`). (지금 판, 올릴 판).
    pub(super) fn fw_begin(&mut self, id: ChId, name: String, img: Arc<Vec<u8>>) -> Result<(String, String), String> {
        let (model, max) = self.fw_limits(id);
        let v = boot::check_image(&img, &model, max).map_err(|e| format!("{e:?}"))?;
        let c = self.ch_mut(id).ok_or("no channel")?;
        if c.state != ChState::Online {
            return Err("not connected".into());
        }
        if c.fw.as_ref().is_some_and(|r| r.busy()) {
            return Err("an update is already running".into());
        }
        let from = c.version.as_ref().map(|v| v.firm.version_str().to_string()).unwrap_or_default();
        let to = v.version_str().to_string();
        c.fw = Some(FwRun {
            step: FwStep::Erase,
            done: 0,
            total: 1,
            state: FwState::Sending,
            to: to.clone(),
            from: from.clone(),
        });
        // 다시 붙을 때 버스를 다시 열지 않는다 (펌웨어가 바뀌면 설정을 다시 보고 사용자가 연다)
        c.reopen = false;
        c.job(Job::FwUpdate { image: img, name });
        Ok((from, to))
    }

    /// 작업 스레드의 진행.
    pub(super) fn fw_progress(&mut self, id: ChId, step: FwStep, done: usize, total: usize) {
        if let Some(r) = self.ch_mut(id).and_then(|c| c.fw.as_mut()) {
            (r.step, r.done, r.total) = (step, done, total);
        }
    }

    /// 보드 쪽이 끝났다: Ok 면 보드가 다시 시작한다.
    pub(super) fn fw_sent(&mut self, id: ChId, r: Result<(), String>) {
        if let Some(run) = self.ch_mut(id).and_then(|c| c.fw.as_mut()) {
            match r {
                Ok(()) => {
                    run.step = FwStep::Install;
                    run.state = FwState::Installing(Instant::now() + INSTALL_WAIT);
                }
                Err(e) => run.state = FwState::Failed(e),
            }
        }
    }

    /// 다시 붙었다: 판이 바뀌었는지 본다.
    pub(super) fn fw_reconnected(&mut self, id: ChId) {
        let name = self.name(id);
        let Some(c) = self.ch_mut(id) else { return };
        let now = c.version.as_ref().map(|v| v.firm.version_str().to_string()).unwrap_or_default();
        let Some(run) = c.fw.as_mut().filter(|r| matches!(r.state, FwState::Installing(_))) else { return };
        let (lvl, msg) = if now == run.to {
            run.state = FwState::Done;
            (Lvl::Ok, format!("{name}: firmware updated {} -> {now}", run.from))
        } else {
            run.state = FwState::Failed(format!("the board still runs {now}"));
            (Lvl::Err, format!("{name}: firmware update did not take: board runs {now}, file was {}", run.to))
        };
        self.logln(lvl, msg);
    }

    /// 캡처용: 진행 모습 (`write` · `installing` · `done` · `failed`).
    pub(super) fn fw_demo(&mut self, id: ChId, stage: &str) {
        let to = match &self.fw {
            Some(FwWin { check: Some(Ok(v)), .. }) => v.version_str().to_string(),
            _ => "V251205R1".into(),
        };
        let Some(c) = self.ch_mut(id) else { return };
        let from = c.version.as_ref().map(|v| v.firm.version_str().to_string()).unwrap_or_default();
        let (step, done, state) = match stage {
            "installing" => (FwStep::Install, 0, FwState::Installing(Instant::now() + INSTALL_WAIT)),
            "done" => (FwStep::Install, 1, FwState::Done),
            "failed" => (FwStep::Verify, 0, FwState::Failed("verify: ERR_BOOT_FW_CRC".into())),
            _ => (FwStep::Write, 58, FwState::Sending),
        };
        c.fw = Some(FwRun { step, done, total: 100, state, to, from });
    }

    /// 다시 붙지 않으면 실패로 (매 프레임).
    pub(super) fn fw_tick(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let mut late = Vec::new();
        for c in &mut self.channels {
            if let Some(run) = &mut c.fw {
                if let FwState::Installing(until) = run.state {
                    if now >= until {
                        run.state = FwState::Failed("the board did not come back".into());
                        late.push(c.id);
                    } else {
                        ctx.request_repaint_after(Duration::from_millis(500));
                    }
                }
            }
        }
        for id in late {
            let name = self.name(id);
            self.logln(Lvl::Err, format!("{name}: firmware update: the board did not come back within 30 s"));
        }
    }

    pub(super) fn fw_dialog(&mut self, ctx: &egui::Context) {
        // 받은 릴리스 파일이 왔으면 올릴 이미지로 (업데이트를 눌러 받은 것이면 바로 시작)
        let got = self.fw.as_ref().and_then(|w| {
            let mut d = lock(&w.download);
            match std::mem::replace(&mut *d, Fetch::Idle) {
                Fetch::Done(f) => Some(f),
                other => {
                    *d = other;
                    None
                }
            }
        });
        if let Some(f) = got {
            self.fw_set(f);
            let go =
                self.fw.as_mut().is_some_and(|w| std::mem::take(&mut w.start_after) && matches!(w.check, Some(Ok(_))));
            if go {
                self.fw_start();
            }
        }
        let repo = self.fw.as_ref().and_then(|w| release::repo_for(&self.fw_limits(w.ch).0));
        let Some(mut w) = self.fw.take() else { return };
        let t = self.t();
        let mut pick = false;
        let mut start = false;
        let mut check_rel = false;
        let mut get_rel: Option<Release> = None;
        let mut source_changed = false;
        // 릴리스로 가져오기면 창을 열 때 한 번 목록을 받는다 (실패하면 "다시 확인" 을 누를 때까지 그대로)
        if !w.from_file && repo.is_some() && matches!(*lock(&w.releases), Fetch::Idle) {
            check_rel = true;
        }
        // 캡처 `_FW=releases[:get|:offline]`: `:get` 이면 맨 위 릴리스로 업데이트를 누른 것처럼, `:offline` 이면 인터넷 없음
        if let Some(auto) = self.shot.as_ref().and_then(|s| s.fw.as_deref()).filter(|v| v.starts_with("releases")) {
            // 저장된 설정의 가져오기와 상관없이 릴리스로
            if w.from_file && matches!(*lock(&w.releases), Fetch::Idle) {
                w.from_file = false;
                check_rel = true;
            }
            if auto.ends_with(":offline") {
                check_rel = false;
                *lock(&w.releases) = Fetch::Failed(release::OFFLINE.into());
            }
            if auto.ends_with(":get") && w.file.is_none() && !w.start_after {
                if let Fetch::Done(list) = &*lock(&w.releases) {
                    get_rel = list.first().filter(|r| r.asset.is_some()).cloned();
                }
            }
        }
        let title = format!("{} — {}", t.fw_title, self.name(w.ch));
        let c = self.ch(w.ch);
        let online = c.is_some_and(|c| c.state == ChState::Online);
        let run = c.and_then(|c| c.fw.clone());
        let busy = run.as_ref().is_some_and(|r| r.busy());
        let board = c.and_then(|c| c.version.as_ref()).map(|v| {
            // 판만 (이름 · 부트로더는 가리키면)
            (
                v.firm.version_str().to_string(),
                format!(
                    "{} {} · {} {}",
                    v.firm.name_str(),
                    v.firm.version_str(),
                    v.boot.name_str(),
                    v.boot.version_str()
                ),
            )
        });
        let board_ver = c.and_then(|c| c.version.as_ref()).map(|v| v.firm.version_str().to_string());
        // 지금 고른 릴리스 (목록이 있을 때)
        let sel_rel: Option<Release> = match &*lock(&w.releases) {
            Fetch::Done(list) if !list.is_empty() => Some(list[w.sel.min(list.len() - 1)].clone()),
            _ => None,
        };
        let dl_busy = matches!(*lock(&w.download), Fetch::Busy);
        // 아래 검사 결과는 지금 가져오기에 맞는 이미지일 때만 보인다
        let file_fits_source = w.file.as_ref().is_some_and(|f| match (&f.tag, w.from_file) {
            (None, true) => true,
            (Some(tag), false) => sel_rel.as_ref().is_some_and(|r| &r.tag == tag),
            _ => false,
        });

        // 신호 편집기와 같은 창: 옮기고 크기를 바꾼다 (모달 아님 — 업데이트 중에도 로그 · 트레이스를 본다).
        // 릴리스 노트는 남는 높이를 채운다.
        let size = [FW_WIN_W, FW_WIN_H];
        let place = !std::mem::replace(&mut w.placed, true);
        let mut notes_h = w.notes_h;
        let mut grip = false;
        theme::window_centered(ctx, &title, &mut w.open, size, place, [true, false], |ui| {
            // 너무 좁게는 못 줄인다 (안내 줄 · 파일 이름). 긴 글은 줄을 바꾼다
            let font = egui::TextStyle::Body.resolve(ui.style());
            let cw = ui.ctx().fonts_mut(|f| f.glyph_width(&font, 'M'));
            // 처음 폭(높이를 내용에 맞추면 처음 폭이 안 먹어서 최소 폭으로 준다). 더 넓게는 끌어서
            ui.set_min_width((cw * FW_MIN_CHARS).max(FW_WIN_W - 44.0));
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            let line = ui.text_style_height(&egui::TextStyle::Body);
            let mut notes: Option<(String, String)> = None;
            egui::Grid::new("fw_grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                theme::field(ui, t.fw_board);
                match &board {
                    Some((firm, boot)) => {
                        ui.label(firm).on_hover_text(boot);
                    }
                    None => {
                        ui.label(theme::text(ui, t.fw_no_board, Tone::Dim));
                    }
                }
                ui.end_row();

                // 가져오기: GitHub 릴리스 / 파일 (저장소를 알 때만 고를 수 있다)
                if repo.is_some() {
                    theme::field(ui, t.fw_source);
                    ui.add_enabled_ui(!busy && !dl_busy, |ui| {
                        ui.horizontal(|ui| {
                            source_changed |= ui.radio_value(&mut w.from_file, false, t.fw_src_release).changed();
                            source_changed |= ui.radio_value(&mut w.from_file, true, t.fw_file).changed();
                        });
                    });
                    ui.end_row();
                }

                if !w.from_file {
                    theme::field(ui, t.fw_release);
                    ui.vertical(|ui| {
                        let rel = lock(&w.releases);
                        match &*rel {
                            Fetch::Idle | Fetch::Busy => {
                                ui.label(theme::text(ui, t.fw_fetching, Tone::Info));
                            }
                            Fetch::Failed(e) => {
                                // 인터넷이 없으면 그렇다고 말하고 파일로 가라고 한다
                                let msg = match e.as_str() {
                                    release::OFFLINE => t.fw_offline.to_string(),
                                    release::LIMIT => t.fw_limit.to_string(),
                                    other => other.to_string(),
                                };
                                ui.label(theme::text(ui, msg, Tone::Warn));
                                if ui.add_enabled(!busy, egui::Button::new(t.fw_retry)).clicked() {
                                    check_rel = true;
                                }
                            }
                            Fetch::Done(list) if list.is_empty() => {
                                ui.label(theme::text(ui, t.fw_no_releases, Tone::Dim));
                            }
                            Fetch::Done(list) => {
                                w.sel = w.sel.min(list.len() - 1);
                                let label = |r: &Release| {
                                    let pre =
                                        if r.prerelease { format!("  ({})", t.fw_prerelease) } else { String::new() };
                                    format!("{}  {}{pre}", r.tag, r.date)
                                };
                                ui.add_enabled_ui(!busy && !dl_busy, |ui| {
                                    egui::ComboBox::from_id_salt("fw_rel").selected_text(label(&list[w.sel])).show_ui(
                                        ui,
                                        |ui| {
                                            for (i, r) in list.iter().enumerate() {
                                                ui.selectable_value(&mut w.sel, i, label(r));
                                            }
                                        },
                                    );
                                });
                                let r = &list[w.sel];
                                if r.asset.is_none() {
                                    ui.label(theme::text(ui, t.fw_no_asset, Tone::Dim));
                                }
                                // 노트는 표 아래에 창 폭 · 남는 높이로 (아래)
                                notes = Some((r.notes.trim().to_string(), r.page.clone()));
                            }
                        }
                    });
                    ui.end_row();
                } else {
                    theme::field(ui, t.fw_file);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!busy, egui::Button::new(t.fw_pick)).clicked() {
                            pick = true;
                        }
                        if let Some(f) = w.file.as_ref().filter(|_| file_fits_source) {
                            // 긴 이름은 … 로 (창 폭은 그대로). 경로는 가리키면
                            ui.add(egui::Label::new(&f.name).truncate()).on_hover_text(format!(
                                "{} · {} B",
                                f.from,
                                fmt::count(f.bytes.len() as u64)
                            ));
                        }
                    });
                    ui.end_row();
                }

                if let Some(check) = w.check.as_ref().filter(|_| file_fits_source) {
                    ui.label("");
                    ui.vertical(|ui| match check {
                        Ok(v) => {
                            let size = w.file.as_ref().map_or(0, |f| f.bytes.len());
                            ui.label(format!("{} · {} B", v.version_str(), fmt::count(size as u64)))
                                .on_hover_text(v.name_str());
                            ui.label(theme::text(ui, t.fw_fits, Tone::Ok));
                            if board_ver.as_deref() == Some(v.version_str()) {
                                ui.label(theme::text(ui, t.fw_same, Tone::Warn));
                            }
                        }
                        Err(e) => {
                            ui.label(theme::text(ui, t.fw_bad[*e as usize], Tone::Err));
                        }
                    });
                    ui.end_row();
                }
            });

            // 릴리스 노트: 창 폭, 높이는 FW_NOTES_LINES 줄. 길면 칸 안에서 스크롤,
            // 아주 길면 GitHub 페이지로
            if let Some((text, page)) = notes.filter(|_| !w.from_file) {
                if !text.is_empty() {
                    // 아래 줄(링크 · 업데이트 · 단계 · 막대 · 결과) 자리는 늘 남긴다: 업데이트를 시작해도 노트 칸이 줄지 않게
                    // 처음은 FW_NOTES_LINES 줄, 창 아래 가장자리를 끌면 바뀐다 (화면 높이의 절반까지)
                    let max_h = (ui.ctx().content_rect().height() * 0.5).max(line * 4.0);
                    let h = notes_h.get_or_insert(line * FW_NOTES_LINES).clamp(line * 3.0, max_h);
                    grip = true;
                    ui.add_space(4.0);
                    theme::well(ui, |ui| {
                        egui::ScrollArea::vertical().id_salt("fw_notes").max_height(h).min_scrolled_height(h).show(
                            ui,
                            |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(theme::text(ui, text, Tone::Dim));
                            },
                        );
                    });
                }
                if !page.is_empty() {
                    ui.hyperlink_to(theme::text(ui, t.fw_open_page, Tone::Info), &page).on_hover_text(&page);
                }
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                // 릴리스면 누르는 순간 받고(아직이면) 검사한 뒤 바로 올린다
                let ready = online
                    && !busy
                    && !dl_busy
                    && if w.from_file {
                        file_fits_source && matches!(w.check, Some(Ok(_)))
                    } else {
                        sel_rel.as_ref().is_some_and(|r| r.asset.is_some())
                    };
                if ui.add_enabled(ready, egui::Button::new(t.fw_start)).clicked() {
                    if w.from_file || (file_fits_source && matches!(w.check, Some(Ok(_)))) {
                        start = true;
                    } else {
                        get_rel = sel_rel.clone();
                    }
                }
                match &*lock(&w.download) {
                    Fetch::Busy => {
                        ui.label(theme::text(ui, t.fw_downloading, Tone::Info));
                    }
                    Fetch::Failed(e) => {
                        let msg = if e == release::OFFLINE { t.fw_offline } else { e.as_str() };
                        ui.label(theme::text(ui, msg, Tone::Err));
                    }
                    _ => {
                        ui.label(theme::text(ui, t.fw_hint, Tone::Dim));
                    }
                }
            });

            if let Some(r) = &run {
                ui.add_space(10.0);
                fw_steps(ui, r, t);
                let frac = match r.state {
                    FwState::Done => 1.0,
                    _ => {
                        let i = FwStep::ALL.iter().position(|s| *s == r.step).unwrap_or(0) as f32;
                        let part = if r.total > 0 { r.done as f32 / r.total as f32 } else { 0.0 };
                        // 쓰기가 가장 길다: 지우기 10 %, 쓰기 75 %, 확인 5 %, 바꿔 끼우기 10 %
                        let share = [0.10, 0.75, 0.05, 0.10];
                        share[..i as usize].iter().sum::<f32>() + share[i as usize] * part
                    }
                };
                // 얇은 막대, 폭은 위 내용만큼 (넓히면 창이 따라 커진다). 단계별 % 는 위 단계 줄에
                let tone = if matches!(r.state, FwState::Failed(_)) { Tone::Err } else { Tone::Info };
                let bar = egui::ProgressBar::new(frac)
                    .desired_width(ui.available_width())
                    .desired_height(6.0)
                    .corner_radius(0.0)
                    .fill(theme::tone(ui, tone));
                ui.add(bar);
                match &r.state {
                    FwState::Sending => {}
                    FwState::Installing(_) => {
                        ui.label(theme::text(ui, t.fw_installing, Tone::Info));
                    }
                    FwState::Done => {
                        ui.label(theme::text(ui, (t.fw_done)(&r.from, &r.to), Tone::Ok));
                    }
                    FwState::Failed(e) => {
                        ui.label(theme::text(ui, (t.fw_failed)(e), Tone::Err));
                    }
                }
            }
            // 폭은 창 폭 그대로 (높이는 내용대로)
            ui.allocate_space(egui::vec2(ui.available_width(), 0.0));
            // 창 아래 가장자리: 끌면 노트 칸 높이가 바뀐다 (높이는 내용대로라 늘어날 곳이 노트뿐)
            if grip {
                // 내용 맨 아래 한 줄(창 아래 가장자리 바로 안)을 끄는 자리로
                let (_, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 10.0), egui::Sense::drag());
                if resp.hovered() || resp.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                }
                if resp.dragged() {
                    if let Some(h) = notes_h.as_mut() {
                        *h += resp.drag_delta().y;
                    }
                }
            }
        });

        w.notes_h = notes_h;
        let id = w.ch;
        let keep = w.open;
        if source_changed {
            // 다음에 열 때도 같은 가져오기로
            self.s.fw_from_file = w.from_file;
        }
        if get_rel.is_some() {
            w.start_after = true;
        }
        self.fw = keep.then_some(w);
        if pick {
            let file = rfd::FileDialog::new().add_filter("Firmware", &["bin"]).pick_file();
            if let Some(p) = file {
                if self.fw.is_none() {
                    self.open_fw(id);
                }
                self.fw_load(p);
            }
        }
        if start {
            self.fw_start();
        }
        if check_rel {
            self.fw_fetch_releases(ctx);
        }
        if let Some(r) = get_rel {
            self.fw_get_release(ctx, r);
        }
    }
}

/// 단계 줄: 지우기 ✓ → 쓰기 72 % → 확인 → 바꿔 끼우기
fn fw_steps(ui: &mut egui::Ui, r: &FwRun, t: &crate::i18n::Tr) {
    let cur = FwStep::ALL.iter().position(|s| *s == r.step).unwrap_or(0);
    let failed = matches!(r.state, FwState::Failed(_));
    ui.horizontal(|ui| {
        for (i, s) in FwStep::ALL.iter().enumerate() {
            if i > 0 {
                ui.label(theme::text(ui, "→", Tone::Dim));
            }
            let name = t.fw_steps[i];
            let (text, tone) = if r.state == FwState::Done || i < cur {
                (format!("{name} ✓"), Tone::Ok)
            } else if i == cur && failed {
                (format!("{name} ✗"), Tone::Err)
            } else if i == cur {
                let pct = if *s == FwStep::Write && r.total > 0 {
                    format!(" {}%", r.done * 100 / r.total)
                } else {
                    String::new()
                };
                (format!("{name}{pct}"), Tone::Info)
            } else {
                (name.to_string(), Tone::Dim)
            };
            ui.label(theme::text(ui, text, tone));
        }
    });
}
