//! 펌웨어 업데이트 창 (규격 `docs/15-device-protocol.md` 7 절).
//!
//! 장치 칸의 `Update...` 나 채널 메뉴에서 연다. 파일을 고르면 판 정보 · 모델 · 크기를 먼저 보고,
//! 업데이트는 그 채널의 작업 스레드가 한다 (`Job::FwUpdate`, 화면은 기다리지 않는다).
//! 보드가 받아 둔 이미지를 검사한 뒤 다시 시작해 바꿔 끼우면 연결이 끊기고, 자동 다시 연결로 붙으면
//! 보드의 판이 파일의 판과 같은지 보고 끝낸다.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use baram_can_core::fmt;
use baram_can_proto::boot::{self, FirmVer, ImageError};
use eframe::egui;

use super::{App, ChState};
use crate::backend::{ChId, FwStep, Job, Lvl};
use crate::theme::{self, Tone};

/// 보드가 다시 시작해 다시 붙을 때까지 기다리는 시간 (내부 플래시에 바꿔 끼우는 데 1 ~ 2 s).
const INSTALL_WAIT: Duration = Duration::from_secs(30);
/// 창 안쪽 폭 (글자 칸). 한국어 안내 줄 · 파일 이름이 한 줄에 들어가는 폭.
const FW_WIN_CHARS: f32 = 56.0;

/// 업데이트 창 (채널 하나).
pub(super) struct FwWin {
    pub ch: ChId,
    pub open: bool,
    /// 고른 파일과 내용.
    file: Option<(PathBuf, Arc<Vec<u8>>)>,
    check: Option<Result<FirmVer, ImageError>>,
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
        self.fw = Some(FwWin { ch: id, open: true, file: None, check: None });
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
        let Some(w) = &self.fw else { return };
        let (model, max) = self.fw_limits(w.ch);
        match std::fs::read(&path) {
            Ok(img) => {
                let check = boot::check_image(&img, &model, max);
                if let Some(w) = &mut self.fw {
                    w.check = Some(check);
                    w.file = Some((path, Arc::new(img)));
                }
            }
            Err(e) => self.logln(Lvl::Err, format!("firmware file {}: {e}", path.display())),
        }
    }

    fn fw_start(&mut self) {
        let Some(w) = &self.fw else { return };
        let (id, Some((path, img)), Some(Ok(v))) = (w.ch, w.file.clone(), w.check) else { return };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(c) = self.ch_mut(id) else { return };
        let from = c.version.as_ref().map(|v| v.firm.version_str().to_string()).unwrap_or_default();
        c.fw = Some(FwRun {
            step: FwStep::Erase,
            done: 0,
            total: 1,
            state: FwState::Sending,
            to: v.version_str().to_string(),
            from,
        });
        // 다시 붙을 때 버스를 다시 열지 않는다 (펌웨어가 바뀌면 설정을 다시 보고 사용자가 연다)
        c.reopen = false;
        c.job(Job::FwUpdate { image: img, name });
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
        let Some(mut w) = self.fw.take() else { return };
        let t = self.t();
        let mut pick = false;
        let mut start = false;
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

        theme::dialog(ctx, &title, &mut w.open, t.close_btn, |ui| {
            // 폭은 고정 (단계 · 결과 글자에 따라 창이 늘었다 줄었다 하지 않게). 긴 글은 줄을 바꾼다
            let font = egui::TextStyle::Body.resolve(ui.style());
            let cw = ui.ctx().fonts_mut(|f| f.glyph_width(&font, 'M'));
            ui.set_width(cw * FW_WIN_CHARS);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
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

                theme::field(ui, t.fw_file);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!busy, egui::Button::new(t.fw_pick)).clicked() {
                        pick = true;
                    }
                    if let Some((p, img)) = &w.file {
                        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        // 긴 이름은 … 로 (창 폭은 그대로). 전체 경로는 가리키면
                        ui.add(egui::Label::new(name).truncate()).on_hover_text(format!(
                            "{} · {} B",
                            p.display(),
                            fmt::count(img.len() as u64)
                        ));
                    }
                });
                ui.end_row();

                if let Some(check) = &w.check {
                    ui.label("");
                    ui.vertical(|ui| match check {
                        Ok(v) => {
                            let size = w.file.as_ref().map_or(0, |f| f.1.len());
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

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let ready = online && !busy && matches!(w.check, Some(Ok(_)));
                if ui.add_enabled(ready, egui::Button::new(t.fw_start)).clicked() {
                    start = true;
                }
                ui.label(theme::text(ui, t.fw_hint, Tone::Dim));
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
        });

        let id = w.ch;
        let keep = w.open;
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
