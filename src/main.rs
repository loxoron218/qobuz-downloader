//! Qobuz Download GUI application.

pub mod api_service;
pub mod app;
pub mod app_error;
pub mod audio_quality;
pub mod auth;
pub mod browse;
pub mod cover_art;
pub mod dashboard;
pub mod download;
pub mod instrument;
pub mod preferences;
pub mod search;
pub mod shell;
pub mod window;

use std::{hint::black_box, process::exit};

use {
    libadwaita::{
        Application,
        gio::ApplicationFlags,
        glib::ExitCode,
        prelude::{ApplicationExt, ApplicationExtManual, GtkWindowExt},
    },
    qobuz_api::api::service_state::QobuzApiService,
};

use crate::{app::AppState, window::assembly::build_window};

fn main() -> ExitCode {
    let app = Application::new(Some("com.qobuz.downloader"), ApplicationFlags::default());

    let activate_handler = app.connect_activate(|app| {
        let api_service = QobuzApiService::new().unwrap_or_else(|e| {
            eprintln!("ERROR: Failed to initialize API service error={e}");
            exit(1);
        });
        let state = AppState::new(api_service);
        let window = build_window(app, &state);
        window.present();
    });
    for _ in [black_box(activate_handler)] {}

    app.run()
}
