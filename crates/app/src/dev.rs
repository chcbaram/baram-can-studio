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
//! | `BARAM_CAN_SCREENSHOT_MENU` | 펼쳐 둘 메뉴 (File · Channel · Trace · View · Help), `About` 이면 정보 창, `Device` 면 장치 목록 |
//! | `BARAM_CAN_SCREENSHOT_LANG` | 화면 언어 (en · ko). 저장된 설정은 바꾸지 않는다 |
//! | `BARAM_CAN_SCREENSHOT_THEME` | 테마 (dark · light). 저장된 설정은 바꾸지 않는다 |
//! | `BARAM_CAN_SCREENSHOT_SIZE` | 창 크기 `가로x세로` (기본 1200x760) |
//! | `BARAM_CAN_SCREENSHOT_DEMO` | `1` 이면 가짜 기록(채널 둘, ID 여럿)을 넣고 찍는다. 숫자면 그 줄 수만큼 (예: 1000000) |
//! | `BARAM_CAN_SCREENSHOT_VIRTUAL` | `1` 이면 가상 장치 둘을 붙여 열고 실제로 받은 것을 찍는다 (`_DEMO` 대신) |
//! | `BARAM_CAN_SCREENSHOT_SIGNALS` | `1` 이면 예제 DBC 를 불러오고 신호 창을 켜고 By ID 줄을 모두 펼친다 |
//! | `BARAM_CAN_SCREENSHOT_PANELS` | `min` · `max`: 크기를 바꿀 수 있는 패널을 모두 최소 · 최대로 고정 (끝까지 끈 모습) |
//! | `BARAM_CAN_SCREENSHOT_OPEN` | 시작할 때 열 기록 파일 (csv · log · asc). 리플레이로 열린다 |
//! | `BARAM_CAN_SCREENSHOT_SEEK` | 리플레이 커서를 둘 시각 (초) |
//! | `BARAM_CAN_SCREENSHOT_POINTER` | 마우스를 둔 자리 `x,y` (화면 좌표, 점). 가리킬 때만 보이는 것을 찍을 때 |
//! | `BARAM_CAN_SCREENSHOT_ZOOM` | 리플레이 진행바를 확대한 구간 `시작:끝` (초) |
//! | `BARAM_CAN_SCREENSHOT_TX` | 송신 목록을 예제 줄(MOTOR · FD 64 바이트)로 채우고 그 번호(1 부터) 줄의 편집 칸을 연다 |
//! | `BARAM_CAN_SCREENSHOT_HOVER` | 마우스로 가리킨 것처럼 그래프 띠 강조: `채널:ID(16진):신호` (신호를 빼면 메시지 전체) |
//! | `BARAM_CAN_SCREENSHOT_GRAPHWIN` | `1` 이면 그래프를 별도 창으로 뗀 상태 (캡처는 메인 창만) |
//! | `BARAM_CAN_SCREENSHOT_WAIT` | 찍기 전에 기다리는 초 (기본 1.5). 그래프에 데이터가 쌓이게 할 때 |
//! | `BARAM_CAN_SCREENSHOT_LOG` | `0` 이면 로그 창을 끈 모습 (README 화면처럼 그래프 자리를 넓게) |
//! | `BARAM_CAN_SCREENSHOT_FONT` | 글자 크기 (px). 저장된 설정은 바꾸지 않는다 |
//! | `BARAM_CAN_SCREENSHOT_BUS` | `_DEMO` 의 CAN2 버스 상태 `warning` · `passive` · `busoff` |
//! | `BARAM_CAN_SCREENSHOT_FW` | `파일[:단계]`: CAN1 의 펌웨어 업데이트 창, 단계 `write` · `installing` · `done` · `failed` (`_DEMO` 와 같이). `releases` 면 저장소 릴리스를 확인 (네트워크), `releases:get` 이면 맨 위 릴리스로 업데이트를 누른 것처럼, `releases:offline` 이면 인터넷 없음 |
//! | `BARAM_CAN_SCREENSHOT_MARKS` | `1` 이면 `_DEMO` 기록에 버스 오류 줄 · 놓친 줄을 섞는다 |
//! | `BARAM_CAN_SCREENSHOT_CAPTURE` | 기록 필터 규칙 (예: `CAN1:100-1FF,~7DF`). 걸고 창을 연다, 버린 수는 예로 채운다 |
//! | `BARAM_CAN_SCREENSHOT_LOST` | `_DEMO` 의 CAN2 가 놓친 수 (상태 줄 `LOST n`) |
//! | `BARAM_CAN_SCREENSHOT_CHANNELS` | `_DEMO` 의 채널 수 (기본 2, 상태 줄이 넘치는지 볼 때) |
//! | `BARAM_CAN_SCREENSHOT_FIND` | Find 칸에 넣을 글자 (화면 필터 시험) |
//!
//! 끝날 때 화면 한 프레임의 CPU 시간(평균 · 최대)을 찍는다. 기록이 많을 때 화면이 느려지는지 볼 때 쓴다.
//! | `BARAM_CAN_SCREENSHOT_VIEW` | 수신 표 보기 `trace` · `byid`, 뒤에 `+ids` 를 붙이면 ID 목록도, `+seq` 면 순번 열도 |
//!
//! 캡처 모드에서는 설정을 저장하지 않는다.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use baram_can_core::log::Dir;
use baram_can_proto::can::{Frame, FrameFormat, IdType};
use eframe::egui;

/// 창이 뜨고 글꼴 · 배치가 자리 잡을 때까지 기다리는 시간.
const SETTLE: Duration = Duration::from_millis(1500);
/// 이 안에 저장이 안 되면 그냥 끝낸다 (창이 안 닫히는 일 방지).
const GIVE_UP: Duration = Duration::from_secs(10);

pub struct Shot {
    path: String,
    pub menu: Option<String>,
    pub theme: Option<String>,
    pub lang: Option<String>,
    /// 가짜 기록 줄 수 (0 이면 안 넣음).
    pub demo: usize,
    pub find: Option<String>,
    pub bus: Option<String>,
    pub fw: Option<String>,
    pub channels: Option<usize>,
    pub lost: Option<u32>,
    pub marks: bool,
    /// 기록 필터 규칙: 걸고 창을 연다 (`_DEMO` 면 버린 수도 보이게).
    pub capture: Option<String>,
    pub virt: bool,
    pub open: Option<String>,
    pub signals: bool,
    pub panels: Option<String>,
    pub seek: Option<f64>,
    pub zoom: Option<(f64, f64)>,
    pub pointer: Option<(f32, f32)>,
    pub tx: Option<usize>,
    pub hover: Option<String>,
    pub graph_win: bool,
    /// 로그 창 (None 이면 설정 그대로).
    pub log: Option<bool>,
    /// 찍기 전에 기다리는 시간.
    wait: Duration,
    pub font: Option<f32>,
    /// 프레임마다 CPU 시간 (s).
    cpu: Vec<f32>,
    pub view: Option<String>,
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
            lang: var("BARAM_CAN_SCREENSHOT_LANG"),
            demo: match var("BARAM_CAN_SCREENSHOT_DEMO").as_deref() {
                None | Some("0") => 0,
                Some(v) => v.parse().unwrap_or(1).max(1),
            },
            find: var("BARAM_CAN_SCREENSHOT_FIND"),
            bus: var("BARAM_CAN_SCREENSHOT_BUS"),
            fw: var("BARAM_CAN_SCREENSHOT_FW"),
            channels: var("BARAM_CAN_SCREENSHOT_CHANNELS").and_then(|v| v.parse().ok()),
            lost: var("BARAM_CAN_SCREENSHOT_LOST").and_then(|v| v.parse().ok()),
            marks: var("BARAM_CAN_SCREENSHOT_MARKS").is_some_and(|v| v != "0"),
            capture: var("BARAM_CAN_SCREENSHOT_CAPTURE"),
            virt: var("BARAM_CAN_SCREENSHOT_VIRTUAL").is_some_and(|v| v != "0"),
            open: var("BARAM_CAN_SCREENSHOT_OPEN"),
            signals: var("BARAM_CAN_SCREENSHOT_SIGNALS").is_some_and(|v| v != "0"),
            panels: var("BARAM_CAN_SCREENSHOT_PANELS"),
            seek: var("BARAM_CAN_SCREENSHOT_SEEK").and_then(|v| v.parse().ok()),
            pointer: var("BARAM_CAN_SCREENSHOT_POINTER").and_then(|v| {
                let (x, y) = v.split_once(',')?;
                Some((x.parse().ok()?, y.parse().ok()?))
            }),
            zoom: var("BARAM_CAN_SCREENSHOT_ZOOM").and_then(|v| {
                let (a, b) = v.split_once(':')?;
                Some((a.parse().ok()?, b.parse().ok()?))
            }),
            tx: var("BARAM_CAN_SCREENSHOT_TX").and_then(|v| v.parse().ok()),
            hover: var("BARAM_CAN_SCREENSHOT_HOVER"),
            graph_win: var("BARAM_CAN_SCREENSHOT_GRAPHWIN").is_some_and(|v| v != "0"),
            log: var("BARAM_CAN_SCREENSHOT_LOG").map(|v| v != "0"),
            wait: var("BARAM_CAN_SCREENSHOT_WAIT")
                .and_then(|v| v.parse::<f64>().ok())
                .map_or(SETTLE, |s| Duration::from_secs_f64(s.clamp(0.5, 60.0))),
            font: var("BARAM_CAN_SCREENSHOT_FONT").and_then(|v| v.parse().ok()),
            cpu: Vec::new(),
            view: var("BARAM_CAN_SCREENSHOT_VIEW"),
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
    pub fn tick(&mut self, ctx: &egui::Context, cpu: Option<f32>) {
        // 처음 몇 프레임은 글꼴 준비 등으로 느리므로 뺀다.
        if let Some(c) = cpu.filter(|_| self.start.elapsed() > Duration::from_millis(500) && !self.requested) {
            self.cpu.push(c);
        }
        if self.done.load(Ordering::SeqCst) || self.start.elapsed() > self.wait + GIVE_UP {
            if self.cpu.len() > 1 {
                let avg = self.cpu.iter().sum::<f32>() / self.cpu.len() as f32;
                let max = self.cpu.iter().cloned().fold(0.0, f32::max);
                eprintln!("frame cpu: avg {:.2} ms, max {:.2} ms ({} frames)", avg * 1e3, max * 1e3, self.cpu.len());
                self.cpu = vec![0.0]; // 한 번만 찍는다 (닫히는 동안 tick 이 더 불린다)
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        // eframe 는 저장된 창 크기를 불러온 뒤 띄우므로(persist_window 와 무관), 뜬 다음 크기를 바꾼다.
        if let Some([w, h]) = self.size.take() {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
        }
        if !self.requested && self.start.elapsed() >= self.wait {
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

/// 캡처용 가짜 기록 `n` 줄 이상: 아래 1.4 초 묶음을 시간을 밀어 가며 되풀이한다.
pub fn demo_frames_n(n: usize) -> Vec<(u64, u8, Dir, Frame)> {
    let one = demo_frames();
    let span = one.last().map_or(0, |x| x.0) + 10_000;
    let mut v = Vec::with_capacity(n + one.len());
    let mut k = 0u64;
    while v.len() < n {
        v.extend(one.iter().map(|(t, ch, d, f)| (t + k * span, *ch, *d, *f)));
        k += 1;
    }
    v
}

/// 캡처용 가짜 기록: (시각 µs, 채널, 방향, 프레임). 채널 1 · 2, 1.4 초 동안.
/// 0x100 은 10 ms 주기로 카운터가 바뀌고, 0x7DF 는 TX 요청, 0x7E8 은 응답, EXT · FD 도 섞었다.
pub fn demo_frames() -> Vec<(u64, u8, Dir, Frame)> {
    let mut v = Vec::new();
    let std = |id, d: &[u8]| Frame::new(id, IdType::Std, FrameFormat::Classic, d).unwrap();
    for i in 0..140u64 {
        let t = i * 10_000;
        let c = i as u8;
        v.push((t, 1, Dir::Rx, std(0x100, &[c, 0x00, 0x12, 0x34, 0x56, 0x78, 0x9A, c.wrapping_mul(3)])));
        if i % 5 == 0 {
            v.push((t + 2_000, 1, Dir::Rx, std(0x123, &[0x11, 0x22, (i / 5) as u8, 0x44])));
        }
        if i % 10 == 0 {
            let ext = Frame::new(0x18DA_F110, IdType::Ext, FrameFormat::Classic, &[0x02, 0x10, 0x03]).unwrap();
            v.push((t + 4_000, 2, Dir::Rx, ext));
            let fd = Frame::new(0x2A0, IdType::Std, FrameFormat::FdBrs, &[(i / 10) as u8; 12]).unwrap();
            v.push((t + 5_000, 2, Dir::Rx, fd));
        }
        if i % 20 == 0 {
            v.push((t + 6_000, 1, Dir::Tx, std(0x7DF, &[0x02, 0x01, 0x0D, 0, 0, 0, 0, 0])));
            v.push((t + 7_500, 1, Dir::Rx, std(0x7E8, &[0x03, 0x41, 0x0D, (i / 2) as u8, 0, 0, 0, 0])));
        }
    }
    v.sort_by_key(|x| x.0);
    v
}

/// 캡처용 가짜 장치 버전 (보드 흉내 `fake_fdcan.py` 와 같은 모양).
pub fn demo_version() -> Option<baram_can_proto::boot::VersionResp> {
    let ver = |v: &str, n: &str, addr: u32| {
        let mut b = Vec::with_capacity(72);
        b.extend_from_slice(&0x5645_5220u32.to_le_bytes());
        let mut field = |s: &str| {
            let mut f = [0u8; 32];
            f[..s.len()].copy_from_slice(s.as_bytes());
            b.extend_from_slice(&f);
        };
        field(v);
        field(n);
        b.extend_from_slice(&addr.to_le_bytes());
        b
    };
    let mut all = ver("B1.0.2", "STM32G4-FDCAN-BOOT", 0x0800_0000);
    all.extend(ver("V1.3.0", "STM32G4-FDCAN-FW", 0x0800_8000));
    all.extend(ver("", "", 0));
    baram_can_proto::boot::VersionResp::decode(&all).ok()
}
