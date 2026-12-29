//! アプリの強制終了の後に、起動した CLI が残らないことの確認。
//!
//! 多くの CLI は、擬似端末がなくなった時点で終わる。それでは終わらない場合を確かめるため、
//! 端末から離れて動き続けるプログラムを CLI の代わりに使う。

use ccterminal_lib::osc::Notice;
use ccterminal_lib::pty::{Launch, Pty, Sink, Size};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::{env, fs, thread};
use tempfile::TempDir;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};

/// 値があるとき、この試験の実行ファイルは「app」か「cli」の役をする。
const ROLE: &str = "CCTERMINAL_TEST_ROLE";
const TEST: [&str; 3] = ["--exact", "child_dies_with_parent", "--nocapture"];
/// CLI の役が、端末から離れた時点で作るファイル。
const DETACHED: &str = "CCTERMINAL_TEST_DETACHED";
const MARK: &str = "CLI の番号: ";

#[link(name = "kernel32")]
extern "system" {
    fn FreeConsole() -> i32;
}

struct Ignore;

impl Sink for Ignore {
    fn notice(&self, _: Notice) {}
    fn output(&self, _: &[u8]) {}
    fn exited(&self, _: u32) {}
}

/// アプリの役: CLI を起動し、番号を知らせて待つ。
fn act_as_app() {
    let launch = Launch {
        program: env::current_exe().unwrap(),
        args: TEST.map(Into::into).into(),
        folder: env::temp_dir(),
        env: vec![(ROLE.into(), "cli".into())],
        size: Size { cols: 80, rows: 24 },
        notice_limit: 4096,
    };
    let pty = Pty::spawn(launch, Arc::new(Ignore)).expect("起動できない");
    eprintln!("{MARK}{}", pty.pid().unwrap());
    // 擬似端末は、カーソルの位置の答えを待つ
    for _ in 0..60 {
        let _ = pty.write(b"\x1b[1;1R");
        thread::sleep(Duration::from_millis(500));
    }
}

/// CLI の役: 端末から離れて動き続ける。
fn act_as_cli() {
    assert_ne!(unsafe { FreeConsole() }, 0);
    fs::write(env::var_os(DETACHED).unwrap(), "").unwrap();
    thread::sleep(Duration::from_secs(30));
}

struct Process(HANDLE);

impl Process {
    fn ended_within(&self, time: Duration) -> bool {
        match unsafe { WaitForSingleObject(self.0, time.as_millis() as u32) } {
            WAIT_OBJECT_0 => true,
            WAIT_TIMEOUT => false,
            other => panic!("確認できない: {other:?}"),
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[test]
fn child_dies_with_parent() {
    match env::var(ROLE).as_deref() {
        Ok("app") => return act_as_app(),
        Ok(_) => return act_as_cli(),
        Err(_) => {}
    }

    let folder = TempDir::new().unwrap();
    let detached = folder.path().join("detached");
    let mut app = Command::new(env::current_exe().unwrap())
        .args(TEST)
        .env(ROLE, "app")
        .env(DETACHED, &detached)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let pid: u32 = BufReader::new(app.stderr.take().unwrap())
        .lines()
        .map_while(Result::ok)
        .find_map(|line| line.strip_prefix(MARK)?.parse().ok())
        .expect("CLI が起動していない");
    let cli = Process(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }.unwrap());
    let start = Instant::now();
    while !detached.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "端末から離れない"
        );
        thread::sleep(Duration::from_millis(50));
    }
    assert!(!cli.ended_within(Duration::ZERO), "強制終了の前に終わった");

    let killed = Instant::now();
    app.kill().unwrap();
    app.wait().unwrap();
    assert!(cli.ended_within(Duration::from_secs(5)), "CLI が残った");
    println!("アプリの強制終了から {:?} で終了", killed.elapsed());
}
