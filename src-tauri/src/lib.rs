//! ccterminal の Rust 側の処理。

pub mod claude;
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
pub mod status;
pub mod store;

/// アプリを起動し、終了まで待つ。
pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("アプリの起動に失敗");
}
