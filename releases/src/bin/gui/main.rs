//! DelSpcZip desktop application.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod theme;

use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let mut startup = app::Startup {
        view: None,
        archive: None,
        screenshot: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--screenshot" => startup.screenshot = args.next().map(PathBuf::from),
            "--view" => startup.view = args.next(),
            "-h" | "--help" => {
                println!(
                    "dzip-gui [archive.zip] [--view extract|create|about] [--screenshot out.png]"
                );
                return Ok(());
            }
            other if other.starts_with('-') => {}
            other => startup.archive = Some(PathBuf::from(other)),
        }
    }

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([980.0, 640.0])
            .with_title("DelSpcZip"),
        ..Default::default()
    };
    eframe::run_native(
        "DelSpcZip",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, startup)))),
    )
}
