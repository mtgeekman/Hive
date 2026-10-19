// Release builds on Windows open no console window beside Hive's own.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::Manager;

mod bench;
mod commands;
mod hive;
#[cfg(test)]
mod phase4_rereview;
#[cfg(test)]
mod phase4_review;
mod ready;

fn main() {
    bench::mark_start();
    tauri::Builder::default()
        .setup(|app| Ok(hive::start(app.handle())?))
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Focused(focused) = event {
                hive::focused(window.app_handle(), *focused);
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::overview,
            commands::cli_status,
            commands::counters,
            commands::place,
            commands::set_hidden,
            commands::create_region,
            commands::update_region,
            commands::delete_region,
            commands::tidy,
            commands::open_session,
            commands::earlier,
            commands::latest,
            commands::payload,
            commands::patch,
            commands::facts,
            commands::open_link,
            bench::bench_mode,
            bench::bench_config,
            bench::bench_memory,
            bench::bench_pause,
            bench::bench_line,
        ])
        .run(tauri::generate_context!())
        .expect("Tauri failed to start Hive");
}
