//! DelSpcZip desktop application.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod theme;
mod settings;
mod update;
mod smart_extract;
mod hashing;
mod batch_queue;
mod archive_browser;

use std::path::PathBuf;
use crate::settings::Settings;
use eframe::egui;

fn main() -> eframe::Result<()> {
    // Initialize logging
    env_logger::init();

    // Load settings before creating the app
    let settings = Settings::load();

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

    // Apply theme from settings
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([settings.window_width, settings.window_height])
            .with_min_inner_size([980.0, 640.0])
            .with_title("DelSpcZip")
            .with_maximized(settings.window_maximized),
        ..Default::default()
    };

    eframe::run_native(
        "DelSpcZip",
        options,
        Box::new(move |cc| {
            // Apply theme from settings
            apply_theme_from_settings(&cc.egui_ctx, &settings);
            Ok(Box::new(app::App::new(cc, startup, settings)))
        }),
    )
}

fn apply_theme_from_settings(ctx: &egui::Context, settings: &Settings) {
    use crate::theme::apply as apply_theme;

    // For now, just use the existing dark theme
    // In the future, we can implement light theme and custom accent colors
    apply_theme(ctx);

    // TODO: Implement light theme and custom accent color support
    match settings.theme_mode {
        crate::settings::ThemeMode::System => {
            // Detect system theme and apply accordingly
            // For now, default to dark
            apply_theme(ctx);
        }
        crate::settings::ThemeMode::Dark => apply_theme(ctx),
        crate::settings::ThemeMode::Light => {
            // TODO: Implement light theme
            apply_theme(ctx);
        }
    }
}