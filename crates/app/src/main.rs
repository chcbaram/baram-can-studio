//! baram-can-studio — stm32g4-fdcan 보드(및 slcan · SocketCAN)용 레트로 GUI.

mod app;
mod backend;
mod settings;
mod theme;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("baram-can-studio")
            .with_inner_size([1200.0, 760.0])
            .with_min_inner_size([800.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native("baram-can-studio", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
