//! ccterminal の Rust 側の処理。

/// アプリを起動し、終了まで待つ。
pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("アプリの起動に失敗");
}
