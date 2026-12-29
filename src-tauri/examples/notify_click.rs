//! 通知を1回表示し、押したことを受け取れるかを確認する。
//!
//! インストール前でも表示できるように、試験用の識別名を一時的に登録し、終わりに消す。

use ccterminal_lib::notify::{show, Message};
use std::sync::mpsc;
use std::time::Duration;
use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{
    RegDeleteTreeW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ,
};

const APP_ID: &str = "local.ccterminal.test";
const KEY: PCWSTR = w!(r"Software\Classes\AppUserModelId\local.ccterminal.test");
const WAIT: Duration = Duration::from_secs(300);

fn register() {
    let name: Vec<u16> = "ccterminal（試験）\0".encode_utf16().collect();
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            KEY,
            w!("DisplayName"),
            REG_SZ.0,
            Some(name.as_ptr().cast()),
            size_of_val(&name[..]) as u32,
        )
    }
    .ok()
    .expect("識別名を登録できない");
}

fn main() {
    register();
    let (sender, receiver) = mpsc::channel();
    let message = Message {
        project: "備品貸出ツール",
        session: "画面の修正",
        state: "入力待ち",
    };
    let shown = show(APP_ID, &message, move || {
        let _ = sender.send(());
    });
    match shown {
        Err(error) => println!("結果: 表示できない（{error}）"),
        Ok(()) => {
            println!("通知を表示しました。5分以内に、通知を1回押してください。");
            match receiver.recv_timeout(WAIT) {
                Ok(()) => println!("結果: 押したことを受け取った"),
                Err(_) => println!("結果: 5分以内に受け取りなし"),
            }
        }
    }
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, KEY) }.ok();
}
