//! 개발용 화면 캡처. 앱이 자기 화면을 PNG 로 저장하고 끝난다.
//! OS 화면 녹화 권한이 필요 없어서, 화면을 고친 뒤 결과를 확인할 때 쓴다.
//!
//! ```text
//! BARAM_CAN_SCREENSHOT=/tmp/shot.png cargo run -p baram-can-studio
//! BARAM_CAN_SCREENSHOT=/tmp/menu.png BARAM_CAN_SCREENSHOT_MENU=View cargo run -p baram-can-studio
//! BARAM_CAN_SCREENSHOT=/tmp/light.png BARAM_CAN_SCREENSHOT_THEME=light cargo run -p baram-can-studio
//! ```
//!
//! | 변수 | 뜻 |
//! |---|---|
//! | `BARAM_CAN_SCREENSHOT` | 저장할 PNG 경로. 이것이 있어야 캡처 모드 |
//! | `BARAM_CAN_SCREENSHOT_MENU` | 펼쳐 둘 메뉴 이름 (File · Channel · View · Help) |
//! | `BARAM_CAN_SCREENSHOT_THEME` | 테마 (dark · light). 저장된 설정은 바꾸지 않는다 |
//! | `BARAM_CAN_SCREENSHOT_SIZE` | 창 크기 `가로x세로` (기본 1200x760) |
//!
//! 캡처 모드에서는 설정을 저장하지 않는다.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;

/// 창이 뜨고 글꼴 · 배치가 자리 잡을 때까지 기다리는 시간.
const SETTLE: Duration = Duration::from_millis(1500);
/// 이 안에 저장이 안 되면 그냥 끝낸다 (창이 안 닫히는 일 방지).
const GIVE_UP: Duration = Duration::from_secs(10);

pub struct Shot {
    path: String,
    pub menu: Option<String>,
    pub theme: Option<String>,
    size: Option<[f32; 2]>,
    start: Instant,
    requested: bool,
    done: Arc<AtomicBool>,
}

impl Shot {
    pub fn from_env() -> Option<Self> {
        let path = std::env::var("BARAM_CAN_SCREENSHOT").ok().filter(|p| !p.is_empty())?;
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        Some(Self {
            path,
            menu: var("BARAM_CAN_SCREENSHOT_MENU"),
            theme: var("BARAM_CAN_SCREENSHOT_THEME"),
            size: Self::size_from_env(),
            start: Instant::now(),
            requested: false,
            done: Arc::new(AtomicBool::new(false)),
        })
    }

    /// 창 크기. `BARAM_CAN_SCREENSHOT_SIZE=1000x700`.
    fn size_from_env() -> Option<[f32; 2]> {
        let v = std::env::var("BARAM_CAN_SCREENSHOT_SIZE").ok()?;
        let (w, h) = v.split_once('x')?;
        Some([w.trim().parse().ok()?, h.trim().parse().ok()?])
    }

    /// 매 프레임 부른다. 때가 되면 캡처를 요청하고, 저장이 끝나면 창을 닫는다.
    pub fn tick(&mut self, ctx: &egui::Context) {
        if self.done.load(Ordering::SeqCst) || self.start.elapsed() > GIVE_UP {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        // eframe 는 저장된 창 크기를 불러온 뒤 띄우므로(persist_window 와 무관), 뜬 다음 크기를 바꾼다.
        if let Some([w, h]) = self.size.take() {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
        }
        if !self.requested && self.start.elapsed() >= SETTLE {
            self.requested = true;
            let (path, done, c2) = (self.path.clone(), self.done.clone(), ctx.clone());
            ctx.request_screenshot(move |img| {
                match save_png(&path, &img) {
                    Ok(()) => eprintln!("screenshot: {path} ({}x{})", img.size[0], img.size[1]),
                    Err(e) => eprintln!("screenshot: {path}: {e}"),
                }
                done.store(true, Ordering::SeqCst);
                c2.request_repaint();
            });
        }
        ctx.request_repaint_after(Duration::from_millis(50));
    }
}

fn save_png(path: &str, img: &egui::ColorImage) -> Result<(), String> {
    let [w, h] = img.size;
    let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().map_err(|e| e.to_string())?;
    wr.write_image_data(&rgba).map_err(|e| e.to_string())
}
