//! 実物の Claude Code での確認。利用者の契約を使い、履歴に試験の会話が1件残る。
//!
//! 通常の試験では実行しない（`--ignored` を付けたときだけ）。3つの試験は、1回の起動の結果を共有する。
//! フォルダの信頼と操作の許可は、利用者の判断が必要なため答えない。尋ねられたときは失敗とする。
//! 会話の記録は有無だけを確認し、中身は読まない。

use ccterminal_lib::osc::{Notice, Reported};
use ccterminal_lib::pty::{Launch, Pty, Sink, Size};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

#[derive(Default)]
struct Recorder {
    notices: Mutex<Vec<(Instant, Notice)>>,
    exit: Mutex<Option<u32>>,
    changed: Condvar,
    output: Mutex<Vec<u8>>,
}

impl Recorder {
    fn has(&self, state: Reported, time: Duration) -> bool {
        let found =
            |list: &[(Instant, Notice)]| list.iter().any(|(_, n)| *n == Notice::State(state));
        let (list, _) = self
            .changed
            .wait_timeout_while(self.notices.lock().unwrap(), time, |list| !found(list))
            .unwrap();
        found(&list)
    }
}

impl Sink for Recorder {
    fn notice(&self, notice: Notice) {
        self.notices.lock().unwrap().push((Instant::now(), notice));
        self.changed.notify_all();
    }
    fn output(&self, bytes: &[u8]) {
        self.output.lock().unwrap().extend_from_slice(bytes);
    }
    fn exited(&self, code: u32) {
        *self.exit.lock().unwrap() = Some(code);
    }
}

/// 実測値を表示し、環境変数 `EVIDENCE_DIR` があるときは、その下のファイルにも残す。
fn note(line: String) {
    println!("{line}");
    let Some(folder) = env::var_os("EVIDENCE_DIR") else {
        return;
    };
    let path = Path::new(&folder).join("real_claude_measured.txt");
    let file = fs::OpenOptions::new().create(true).append(true).open(path);
    writeln!(file.unwrap(), "{line}").unwrap();
}

/// 1回の起動で確かめたこと。
struct Facts {
    notices: Vec<Notice>,
    record_before: bool,
    record_after: bool,
    first_id: String,
    id_after_done: Option<String>,
    id_after_clear: Option<String>,
}

fn home() -> PathBuf {
    env::var_os("USERPROFILE").unwrap().into()
}

fn has_record(id: &str) -> bool {
    fs::read_dir(home().join(".claude/projects"))
        .unwrap()
        .flatten()
        .any(|folder| folder.path().join(format!("{id}.jsonl")).is_file())
}

/// 動作中の一覧から、起動したプログラムの番号で会話の番号を探す。
fn id_of(claude: &Path, pid: u32) -> Option<String> {
    let start = Instant::now();
    let output = Command::new(claude)
        .args(["agents", "--json"])
        .output()
        .ok()?;
    note(format!("動作中の一覧: {:?}", start.elapsed()));
    let rows: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    let row = rows.as_array()?.iter().find(|row| row["pid"] == pid)?;
    Some(row["sessionId"].as_str()?.to_owned())
}

/// 知らせ1件の長さ（「ESC ]」と終わりの記号を除く）の最大。
fn longest_notice(output: &[u8]) -> usize {
    let head = b"\x1b]7501;";
    (0..output.len())
        .filter(|&at| output[at..].starts_with(head))
        .filter_map(|at| output[at + 2..].iter().position(|b| matches!(b, 7 | 0x1b)))
        .max()
        .unwrap_or(0)
}

/// 文字を入れて送信する。続けて届いた改行は貼り付けとして扱われるため、間を空ける。
fn submit(pty: &Pty, text: &str) {
    pty.write(text.as_bytes()).unwrap();
    thread::sleep(Duration::from_millis(500));
    pty.write(b"\r").unwrap();
}

/// 日本語と空白を含む名前のフォルダで、実物を起動する。
fn launch(claude: &Path, option: &str, id: &str, recorder: &Arc<Recorder>) -> Result<Pty, String> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/備品貸出 ツール");
    fs::create_dir_all(&folder).unwrap();
    let launch = Launch {
        program: claude.into(),
        args: [option, id, "--model", "haiku"].map(Into::into).into(),
        folder,
        env: Vec::new(),
        size: Size {
            cols: 110,
            rows: 40,
        },
        notice_limit: 4096,
    };
    let pty = Pty::spawn(launch, recorder.clone()).map_err(|e| e.to_string())?;
    // 擬似端末は、カーソルの位置の答えを待つ
    thread::sleep(Duration::from_millis(300));
    pty.write(b"\x1b[1;1R").unwrap();
    Ok(pty)
}

static FACTS: LazyLock<Result<Facts, String>> = LazyLock::new(run);

fn run() -> Result<Facts, String> {
    // この試験を Claude Code の中から実行しても、利用者の起動と同じ条件にする
    for (name, _) in env::vars_os() {
        let upper = name.to_string_lossy().to_uppercase();
        if upper.starts_with("CLAUDE") || upper.starts_with("ANTHROPIC") {
            env::remove_var(&name);
        }
    }
    let claude = home().join(".local/bin/claude.exe");
    let start = Instant::now();
    let version = Command::new(&claude)
        .arg("--version")
        .output()
        .map_err(|e| e.to_string())?;
    note(format!(
        "版: {} {:?}",
        String::from_utf8_lossy(&version.stdout).trim(),
        start.elapsed()
    ));

    let id = uuid::Uuid::new_v4().to_string();
    let recorder = Arc::new(Recorder::default());
    let start = Instant::now();
    let pty = launch(&claude, "--session-id", &id, &recorder)?;
    let pid = pty.pid().unwrap();

    let failed = |what: &str| {
        pty.kill();
        let log = env::var_os("EVIDENCE_DIR").map(PathBuf::from);
        if let Some(log) = log {
            let _ = fs::write(
                log.join("real_claude_output.bin"),
                &*recorder.output.lock().unwrap(),
            );
        }
        Err(format!("{what}が届かない"))
    };
    if !recorder.has(Reported::Idle, Duration::from_secs(20)) {
        return failed("最初の状態（フォルダの信頼の確認で止まった可能性）");
    }
    note(format!("最初の状態まで: {:?}", start.elapsed()));
    thread::sleep(Duration::from_secs(1));
    let record_before = has_record(&id);

    submit(&pty, "「はい」とだけ答えて。道具は使わない。");
    if !recorder.has(Reported::Working, Duration::from_secs(5)) {
        pty.write(b"\r").unwrap();
    }
    if !recorder.has(Reported::Done, Duration::from_secs(60)) {
        return failed("完了");
    }
    let record_after = has_record(&id);
    let id_after_done = id_of(&claude, pid);

    thread::sleep(Duration::from_secs(1));
    submit(&pty, "/clear");
    let mut id_after_clear = None;
    for _ in 0..10 {
        thread::sleep(Duration::from_secs(1));
        id_after_clear = id_of(&claude, pid);
        if id_after_clear != id_after_done {
            break;
        }
    }
    let cleared = id_after_clear.clone().unwrap_or_default();
    note(format!("/clear の直後の記録: {}", has_record(&cleared)));
    submit(&pty, "/exit");
    thread::sleep(Duration::from_secs(2));
    pty.kill();
    note(format!("終了後の記録: {}", has_record(&cleared)));

    // /clear だけの会話を、番号の指定で再開できるか
    let resumed = Arc::new(Recorder::default());
    let again = launch(&claude, "--resume", &cleared, &resumed)?;
    let clear_resumed = resumed.has(Reported::Idle, Duration::from_secs(10));
    thread::sleep(Duration::from_secs(1));
    note(format!(
        "/clear だけの会話の再開: 状態の知らせ {clear_resumed}、終了コード {:?}、番号の一致 {}",
        *resumed.exit.lock().unwrap(),
        id_of(&claude, again.pid().unwrap()).as_ref() == Some(&cleared)
    ));
    again.kill();

    let list = recorder.notices.lock().unwrap();
    for (at, notice) in list.iter() {
        note(format!("{:>8.3}秒 {notice:?}", (*at - start).as_secs_f64()));
    }
    note(format!(
        "知らせの最大の長さ: {} バイト",
        longest_notice(&recorder.output.lock().unwrap())
    ));
    Ok(Facts {
        notices: list.iter().map(|(_, notice)| *notice).collect(),
        record_before,
        record_after,
        first_id: id,
        id_after_done,
        id_after_clear,
    })
}

fn facts() -> &'static Facts {
    FACTS.as_ref().unwrap_or_else(|error| panic!("{error}"))
}

/// Rust 側の返事だけで、実物の状態の知らせが始まる（詳細設計書 7章 No.2、No.3）。
#[test]
#[ignore = "実物の Claude Code を起動する"]
fn real_status_sequence() {
    let notices = &facts().notices;
    assert_eq!(notices[0], Notice::Query);
    let position = |state| notices.iter().position(|n| *n == Notice::State(state));
    let idle = position(Reported::Idle).expect("idle がない");
    let working = position(Reported::Working).expect("working がない");
    let done = position(Reported::Done).expect("done がない");
    assert!(idle < working && working < done, "{notices:?}");
}

/// 日本語と空白を含む名前のフォルダでも、会話の番号で記録を探せる（詳細設計書 7章 No.4）。
#[test]
#[ignore = "実物の Claude Code を起動する"]
fn real_record_in_japanese_folder() {
    assert!(!facts().record_before, "指示の前に記録がある");
    assert!(facts().record_after, "応答の後に記録がない");
}

/// 起動したプログラムの番号で行を探せ、/clear の後は番号が変わる（詳細設計書 7章 No.5）。
#[test]
#[ignore = "実物の Claude Code を起動する"]
fn real_clear_changes_id() {
    let facts = facts();
    assert_eq!(facts.id_after_done.as_ref(), Some(&facts.first_id));
    let after = facts
        .id_after_clear
        .as_ref()
        .expect("/clear の後に行がない");
    assert_ne!(after, &facts.first_id);
}
