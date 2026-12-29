//! 同梱した擬似端末の部品が、Windows に組み込みの部品より優先して使われることの確認。

use portable_pty::{native_pty_system, PtySize};
use std::fs;
use std::path::PathBuf;
use windows::core::w;
use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};

fn loaded_conpty() -> Option<PathBuf> {
    let mut buffer = [0u16; 1024];
    let length = unsafe {
        let module = GetModuleHandleW(w!("conpty.dll")).ok()?;
        GetModuleFileNameW(Some(module), &mut buffer) as usize
    };
    Some(PathBuf::from(String::from_utf16_lossy(&buffer[..length])))
}

#[test]
fn bundled_conpty_is_loaded() {
    let _pair = native_pty_system()
        .openpty(PtySize::default())
        .expect("擬似端末を作れない");

    // 読み込まれた部品と、その隣の OpenConsole.exe が、取得した版と同じ中身
    let loaded = loaded_conpty().expect("conpty.dll が読み込まれていない");
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("conpty");
    for name in ["conpty.dll", "OpenConsole.exe"] {
        assert_eq!(
            fs::read(loaded.with_file_name(name)).unwrap(),
            fs::read(source.join(name)).unwrap(),
            "取得した版と異なる: {name}"
        );
    }
}
