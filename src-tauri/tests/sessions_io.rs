//! 出力、入力、大きさの変更。先に `npm run fake` で、試験用の代役をビルドする。

use ccterminal_lib::claude::{Claude, TIMEOUT};
use ccterminal_lib::contract::{Error, StartSession};
use ccterminal_lib::pty::Size;
use ccterminal_lib::sessions::{Place, Sessions, QUERY_WAIT};
use std::path::Path;
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;
use tempfile::TempDir;

fn open(root: &TempDir) -> Sessions {
    let home = root.path().join("claude");
    std::fs::create_dir(&home).unwrap();
    let claude = Claude {
        program: Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/debug/examples/fake_claude.exe"),
        env: vec![("FAKE_CLAUDE_DIR".into(), home.clone().into())],
        timeout: TIMEOUT,
    };
    let place = Place {
        settings: root.path().join("settings"),
        records: home.join("projects"),
        claude: Box::new(move || Some(claude.clone())),
        query_wait: QUERY_WAIT,
    };
    Sessions::new(place, Box::new(|_| {}))
}

/// 画面の代わり。出力をためて、表示の完了と、端末としての返事を送る。
struct Screen {
    sessions: Sessions,
    tab_id: u32,
    text: Arc<(Mutex<String>, Condvar)>,
}

impl Screen {
    fn start(sessions: &Sessions, folder: &Path) -> Self {
        let (sender, receiver) = mpsc::channel::<Vec<u8>>();
        let request = StartSession {
            project_path: folder.into(),
            cols: 80,
            rows: 24,
        };
        let output = Box::new(move |bytes| drop(sender.send(bytes)));
        let tab_id = sessions.start(request, output).unwrap().tab_id;
        let text = Arc::new((Mutex::new(String::new()), Condvar::new()));
        let (showing, all) = (sessions.clone(), text.clone());
        thread::spawn(move || {
            let mut bytes = Vec::new();
            for part in receiver {
                if part.windows(4).any(|w| w == b"\x1b[6n") {
                    // 早すぎる返事は、受け取られないことがある
                    thread::sleep(Duration::from_millis(300));
                    showing.write_input(tab_id, "\x1b[1;1R").unwrap();
                }
                bytes.extend(part);
                *all.0.lock().unwrap() = String::from_utf8_lossy(&bytes).into_owned();
                all.1.notify_all();
                showing.ack(tab_id);
            }
        });
        let screen = Self {
            sessions: sessions.clone(),
            tab_id,
            text,
        };
        screen.wait("state=idle");
        screen
    }

    fn input(&self, text: &str) -> Result<(), Error> {
        self.sessions.write_input(self.tab_id, text)
    }

    /// 指定の文字が表示されるまで待ち、すべての出力を返す。
    fn wait(&self, expected: &str) -> String {
        let text = self.text.0.lock().unwrap();
        let missing = |text: &mut String| !text.contains(expected);
        let limit = Duration::from_secs(30);
        let (text, result) = self
            .text
            .1
            .wait_timeout_while(text, limit, missing)
            .unwrap();
        assert!(!result.timed_out(), "「{expected}」が届かない");
        text.clone()
    }
}

#[test]
fn sixteen_sessions_output() {
    let root = TempDir::new().unwrap();
    let sessions = open(&root);
    let screens: Vec<_> = thread::scope(|scope| {
        let starting: Vec<_> = (0..16)
            .map(|_| scope.spawn(|| Screen::start(&sessions, root.path())))
            .collect();
        starting.into_iter().map(|s| s.join().unwrap()).collect()
    });
    // 上限の64KBを超える量を、同時に出力する
    for screen in &screens {
        screen.input("flood 200\r").unwrap();
    }
    let rows = 200 * 1024 / 102;
    for screen in &screens {
        let text = screen.wait("出力の終わり");
        assert_eq!(text.matches("0123456789").count(), rows * 10);
    }
}

#[test]
fn write_after_exit_refused() {
    let root = TempDir::new().unwrap();
    let sessions = open(&root);
    let screen = Screen::start(&sessions, root.path());
    screen.input("こんにちは\r").unwrap();
    screen.wait("受信: こんにちは");
    screen.input("exit 0\r").unwrap();
    let refused = (0..100).any(|_| {
        thread::sleep(Duration::from_millis(50));
        screen.input("a") == Err(Error::SessionEnded)
    });
    assert!(refused);
    // 終了した後と、存在しない番号は無視する
    let size = Size { cols: 90, rows: 30 };
    sessions.resize(screen.tab_id, size);
    sessions.resize(99, size);
    sessions.ack(99);
    assert_eq!(sessions.write_input(99, "a"), Err(Error::SessionEnded));
}

#[test]
fn resize_reaches_cli() {
    let root = TempDir::new().unwrap();
    let sessions = open(&root);
    let screen = Screen::start(&sessions, root.path());
    screen.input("size\r").unwrap();
    screen.wait("大きさ: 80x24");
    let size = Size {
        cols: 101,
        rows: 37,
    };
    sessions.resize(screen.tab_id, size);
    screen.input("size\r").unwrap();
    screen.wait("大きさ: 101x37");
}
