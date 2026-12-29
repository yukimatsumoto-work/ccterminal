//! 擬似端末の起動、返事、終了の検知の確認。CLI は試験用の代役（fake_claude）。

use ccterminal_lib::osc::{Notice, Reported};
use ccterminal_lib::pty::{Launch, Pty, Sink, Size};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(20);

#[derive(Default)]
struct Received {
    notices: Vec<Notice>,
    output: Vec<u8>,
    exit: Vec<u32>,
}

impl Received {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.output).into_owned()
    }
}

#[derive(Default)]
struct Recorder {
    received: Mutex<Received>,
    changed: Condvar,
}

impl Recorder {
    fn update(&self, change: impl FnOnce(&mut Received)) {
        change(&mut self.received.lock().unwrap());
        self.changed.notify_all();
    }

    fn wait(&self, what: &str, done: impl Fn(&Received) -> bool) {
        let (received, result) = self
            .changed
            .wait_timeout_while(self.received.lock().unwrap(), WAIT, |r| !done(r))
            .unwrap();
        assert!(
            !result.timed_out(),
            "{what}が届かない: {:?} {:?}",
            received.notices,
            received.text()
        );
    }
}

impl Sink for Recorder {
    fn notice(&self, notice: Notice) {
        self.update(|r| r.notices.push(notice));
    }
    fn output(&self, bytes: &[u8]) {
        self.update(|r| r.output.extend_from_slice(bytes));
    }
    fn exited(&self, code: u32) {
        self.update(|r| r.exit.push(code));
    }
}

fn fake() -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/examples/fake_claude.exe");
    assert!(path.is_file(), "先に npm run fake を実行する");
    path
}

fn start(home: &TempDir, folder: &Path) -> (Pty, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let launch = Launch {
        program: fake(),
        args: vec![
            "--session-id".into(),
            "11111111-1111-4111-8111-111111111111".into(),
        ],
        folder: folder.into(),
        env: vec![("FAKE_CLAUDE_DIR".into(), home.path().into())],
        size: Size { cols: 80, rows: 24 },
        notice_limit: 4096,
    };
    let pty = Pty::spawn(launch, recorder.clone()).expect("起動できない");
    // 擬似端末は、開始時にカーソルの位置を尋ねる。画面の部品の代わりに答える
    recorder.wait("カーソルの位置の問い合わせ", |r| {
        r.text().contains("\x1b[6n")
    });
    pty.write(b"\x1b[1;1R").unwrap();
    (pty, recorder)
}

fn has(state: Reported) -> impl Fn(&Received) -> bool {
    move |r| r.notices.contains(&Notice::State(state))
}

#[test]
fn reply_starts_status() {
    let home = TempDir::new().unwrap();
    let (pty, received) = start(&home, home.path());
    received.wait("最初の状態", has(Reported::Idle));
    pty.write("ask\r".as_bytes()).unwrap();
    received.wait("入力待ち", has(Reported::Blocked));
    pty.write("1\r".as_bytes()).unwrap();
    received.wait("完了", has(Reported::Done));

    use Reported::*;
    let expected: Vec<_> = [Idle, Working, Blocked, Working, Done]
        .map(Notice::State)
        .into();
    let notices = received.received.lock().unwrap().notices.clone();
    assert_eq!(notices[0], Notice::Query);
    assert_eq!(notices[1..], expected);
    pty.kill();
}

#[test]
fn exit_code_is_reported() {
    for (line, code) in [("/exit\r", 0), ("exit 3\r", 3)] {
        let home = TempDir::new().unwrap();
        let (pty, received) = start(&home, home.path());
        received.wait("最初の状態", has(Reported::Idle));
        pty.write("最後の出力\r".as_bytes()).unwrap();
        pty.write(line.as_bytes()).unwrap();
        received.wait("終了", |r| !r.exit.is_empty());
        let end = received.received.lock().unwrap();
        assert_eq!(end.exit, [code]);
        assert!(end.text().contains("受信: 最後の出力"), "{:?}", end.text());
        // 終了後の大きさの変更は無視される
        pty.resize(Size { cols: 90, rows: 30 }).unwrap();
    }

    let home = TempDir::new().unwrap();
    let (pty, received) = start(&home, home.path());
    pty.kill();
    received.wait("停止による終了", |r| !r.exit.is_empty());
}

#[test]
fn japanese_roundtrip() {
    let home = TempDir::new().unwrap();
    let folder = home.path().join("備品貸出 ツール");
    std::fs::create_dir(&folder).unwrap();
    let (pty, received) = start(&home, &folder);
    received.wait("最初の状態", has(Reported::Idle));

    pty.write("日本語の指示、髙橋\r".as_bytes()).unwrap();
    received.wait("日本語の応答", |r| {
        r.text().contains("受信: 日本語の指示、髙橋")
    });
    pty.resize(Size {
        cols: 200,
        rows: 40,
    })
    .unwrap();
    pty.write("where\r".as_bytes()).unwrap();
    received.wait("作業フォルダ", |r| {
        r.text().contains("備品貸出 ツール")
    });
    pty.write("size\r".as_bytes()).unwrap();
    received.wait("変更後の大きさ", |r| {
        r.text().contains("大きさ: 200x40")
    });
    pty.kill();
}
