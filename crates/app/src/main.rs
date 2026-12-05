//! baram-can-studio — stm32g4-fdcan 보드(및 slcan · SocketCAN)용 레트로 GUI.

// Windows 릴리스: 두 번 눌러 열 때 콘솔 창이 같이 뜨지 않게 (GUI 프로그램). `ctl` · `icon` 은 실행한 터미널에 붙여 출력한다.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod backend;
mod ctl;
mod dev;
mod i18n;
mod icon;
mod recorder;
mod release;
mod replay;
mod settings;
mod theme;

/// Windows GUI 프로그램은 콘솔이 없다: 터미널에서 실행했으면 그 콘솔에 붙인다 (`ctl` 의 출력이 보이게).
#[cfg(windows)]
fn attach_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(pid: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    // 실패하면(탐색기에서 실행) 그냥 둔다
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_console() {}

fn main() -> eframe::Result {
    // `baram-can-studio ctl ...`: 떠 있는 창을 다룬다 (창을 띄우지 않는다)
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "ctl" || a == "icon") {
        attach_console();
    }
    if args.get(1).is_some_and(|a| a == "ctl") {
        std::process::exit(ctl::cli(&args[2..]));
    }
    // `baram-can-studio icon DIR`: 배포용 아이콘 파일(PNG · .icns · .ico)을 쓴다
    if args.get(1).is_some_and(|a| a == "icon") {
        let dir = args.get(2).map_or_else(|| std::path::PathBuf::from("."), std::path::PathBuf::from);
        match icon::write_files(&dir) {
            Ok(()) => println!("wrote {}", dir.display()),
            Err(e) => {
                eprintln!("icon: {e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            // 제목에 판도 (run_native 의 이름은 설정 저장 위치라 그대로 둔다)
            .with_title(concat!("baram-can-studio v", env!("CARGO_PKG_VERSION")))
            .with_inner_size([1200.0, 760.0])
            .with_min_inner_size([800.0, 500.0])
            // 창 · Dock · 작업 표시줄 아이콘 (코드로 그린다: icon.rs)
            .with_icon(eframe::egui::IconData { rgba: icon::rgba(256), width: 256, height: 256 }),
        // 개발용 캡처 때 바꾼 창 크기를 저장하지 않는다 (크기는 dev::Shot 이 바꾼다).
        persist_window: std::env::var_os("BARAM_CAN_SCREENSHOT").is_none(),
        ..Default::default()
    };
    eframe::run_native("baram-can-studio", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
