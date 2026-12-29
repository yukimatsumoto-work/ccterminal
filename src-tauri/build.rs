use std::path::Path;

/// 擬似端末の部品。tauri.conf.json の resources により、実行ファイルと同じ場所に置かれる。
const CONPTY_FILES: [&str; 2] = ["conpty/conpty.dll", "conpty/OpenConsole.exe"];

fn main() {
    for file in CONPTY_FILES {
        println!("cargo:rerun-if-changed={file}");
        assert!(
            Path::new(file).is_file(),
            "{file} がない。先に scripts/fetch-conpty.ps1 を実行する"
        );
    }
    tauri_build::build()
}
