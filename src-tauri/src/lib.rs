//! ccterminal の Rust 側の処理。

pub mod claude;
pub mod commands;
pub mod contract;
pub mod flow;
pub mod folder;
pub mod job;
pub mod model;
pub mod notify;
pub mod osc;
pub mod pty;
pub mod record;
pub mod resume;
pub mod sessions;
pub mod status;
pub mod store;
pub mod watch;

use tauri::plugin::{Builder as PluginBuilder, TauriPlugin};
use tauri::{Manager, Url, Wry};

/// アプリを起動し、終了まで待つ。
pub fn run() {
    tauri::Builder::default()
        // 2つ目の起動をできるだけ早く止めるため、最初に登録する
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            commands::show_window(app);
        }))
        .plugin(stay_in_app())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            app.manage(commands::watch(app.handle().clone()));
            app.manage(commands::sessions(app.handle().clone()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::load_workspace,
            commands::save_layout,
            commands::start_session,
            commands::open_saved_session,
            commands::ack_output,
            commands::write_input,
            commands::resize_session,
            commands::close_session,
            commands::list_closed_sessions,
            commands::list_history,
            commands::exit_app,
            commands::pick_folder,
            commands::check_folder,
            commands::list_folder,
            commands::watch_folders,
            commands::open_in_explorer,
            commands::open_with_default_app,
        ])
        .run(tauri::generate_context!())
        .expect("アプリの起動に失敗");
}

/// アプリの画面以外への移動を防ぐ。移動すると、作業中の画面が消えるため。
fn stay_in_app() -> TauriPlugin<Wry> {
    PluginBuilder::new("stay-in-app")
        .on_navigation(|_, url| is_app_page(url))
        .build()
}

fn is_app_page(url: &Url) -> bool {
    let page = if tauri::is_dev() {
        "http://localhost:5173"
    } else {
        "http://tauri.localhost"
    };
    url.origin().ascii_serialization() == page
}
