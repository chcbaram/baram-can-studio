//! baram-can-studio — stm32g4-fdcan 보드(및 slcan · SocketCAN)용 레트로 GUI.

mod app;
mod backend;
mod ctl;
mod dev;
mod i18n;
mod recorder;
mod replay;
mod settings;
mod theme;

fn main() -> eframe::Result {
    // `baram-can-studio ctl ...`: 떠 있는 창을 다룬다 (창을 띄우지 않는다)
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "ctl") {
        std::process::exit(ctl::cli(&args[2..]));
    }
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("baram-can-studio")
            .with_inner_size([1200.0, 760.0])
            .with_min_inner_size([800.0, 500.0]),
        // 개발용 캡처 때 바꾼 창 크기를 저장하지 않는다 (크기는 dev::Shot 이 바꾼다).
        persist_window: std::env::var_os("BARAM_CAN_SCREENSHOT").is_none(),
        ..Default::default()
    };
    eframe::run_native("baram-can-studio", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
