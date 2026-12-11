// no windows_subsystem attribute: the binary doubles as a CLI

mod api;
mod app;
mod canvas;
mod cli;
mod config;
mod diff;
mod graph;
mod run;
mod spec;
mod theme;
mod ui;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = cli::run(&args) {
        std::process::exit(code);
    }
    let opts = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Automation Studio")
            .with_app_id("automation-studio")
            .with_inner_size([1240.0, 780.0])
            .with_min_inner_size([960.0, 600.0]),
        ..Default::default()
    };
    if let Err(e) = eframe::run_native("Automation Studio", opts, Box::new(|cc| Ok(Box::new(app::App::new(cc))))) {
        eprintln!("automation-studio: {e}");
        std::process::exit(1);
    }
}
