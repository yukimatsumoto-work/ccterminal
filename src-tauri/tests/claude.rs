//! 試験用の代役を使った確認。先に `npm run fake` でビルドする。

use ccterminal_lib::claude::{supports_status, Agent, Claude, Start, TIMEOUT};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs, process};
use tempfile::TempDir;

fn fake(home: &TempDir) -> Claude {
    Claude {
        program: Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/debug/examples/fake_claude.exe"),
        env: vec![("FAKE_CLAUDE_DIR".into(), home.path().into())],
        timeout: TIMEOUT,
    }
}

fn set(home: &TempDir, name: &str, text: &str) {
    fs::write(home.path().join(name), text).unwrap();
}

#[test]
fn version_boundary() {
    let home = TempDir::new().unwrap();
    let claude = fake(&home);
    let table = [
        ("2.1.294 (Claude Code)", Some((2, 1, 294)), false),
        ("2.1.295 (Claude Code)", Some((2, 1, 295)), true),
        ("2.2.0 (Claude Code)", Some((2, 2, 0)), true),
        ("1.9.999 (Claude Code)", Some((1, 9, 999)), false),
        ("2.1.335-beta.1 (Claude Code)", Some((2, 1, 335)), true),
        // 読み取れないときは、新しい版と同じ扱い
        ("Claude Code", None, true),
        ("fail", None, true),
    ];
    for (text, version, supported) in table {
        set(&home, "version.txt", text);
        assert_eq!(claude.version(), version, "{text}");
        assert_eq!(supports_status(version), supported, "{text}");
    }
}

#[test]
fn launch_args() {
    let id = || "new".to_owned();
    let table = [
        (Start::New { id: id() }, "--session-id new"),
        (Start::Resume { id: id() }, "--resume new"),
        (
            Start::Fork {
                from: "old".into(),
                id: id(),
            },
            "--resume old --fork-session --session-id new",
        ),
    ];
    for (start, expected) in table {
        let args: Vec<_> = start
            .args()
            .into_iter()
            .map(|arg| arg.into_string().unwrap())
            .collect();
        assert_eq!(args.join(" "), expected);
        assert_eq!(start.id(), "new");
    }
}

#[test]
fn agents_are_listed() {
    let home = TempDir::new().unwrap();
    assert_eq!(fake(&home).agents(), Some(Vec::new()));
    fs::create_dir(home.path().join("live")).unwrap();
    let pid = process::id();
    set(
        &home,
        "live/1.json",
        &format!(r#"{{"pid":{pid},"sessionId":"a","status":"idle"}}"#),
    );
    // 番号のない行は無視する
    set(&home, "live/2.json", &format!(r#"{{"pid":{pid}}}"#));
    let expected = vec![Agent {
        pid,
        id: "a".into(),
    }];
    assert_eq!(fake(&home).agents(), Some(expected));
}

#[test]
fn agents_unavailable() {
    let home = TempDir::new().unwrap();
    set(&home, "agents_fail", "");
    assert_eq!(fake(&home).agents(), None);

    // 上限を超えたら、待つのをやめる
    let home = TempDir::new().unwrap();
    set(&home, "agents_delay_ms", "3000");
    let slow = Claude {
        timeout: Duration::from_millis(300),
        ..fake(&home)
    };
    let start = Instant::now();
    assert_eq!(slow.agents(), None);
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn cli_not_found() {
    let root = TempDir::new().unwrap();
    let make = |name: &str| -> PathBuf {
        let folder = root.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    };
    let (empty, first, second, home) = (make("空"), make("1"), make("2"), make("home"));
    let path = env::join_paths([&empty, &first, &second]).unwrap();
    let find = |home: Option<&Path>| Claude::find(Some(&path), home).map(|found| found.program);

    assert_eq!(find(Some(&home)), None);
    assert!(Claude::find(None, None).is_none());

    // PATH にないときは、利用者のフォルダ
    let own = make(r"home\.local\bin").join("claude.exe");
    fs::write(&own, "").unwrap();
    assert_eq!(find(Some(&home)), Some(own));

    // PATH が優先。先にあるものを使う
    fs::write(second.join("claude.exe"), "").unwrap();
    assert_eq!(find(Some(&home)), Some(second.join("claude.exe")));
    fs::write(first.join("claude.exe"), "").unwrap();
    assert_eq!(find(Some(&home)), Some(first.join("claude.exe")));
}

#[test]
fn npm_install_found() {
    let root = TempDir::new().unwrap();
    let make = |name: &str| -> PathBuf {
        let folder = root.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    };
    let (npm, other, home) = (make("npm"), make("1"), make("home"));
    let real = make(r"npm\node_modules\@anthropic-ai\claude-code\bin").join("claude.exe");
    fs::write(&real, "").unwrap();
    let find = |folders: &[&PathBuf]| {
        let path = env::join_paths(folders).unwrap();
        Claude::find(Some(&path), Some(&home)).map(|found| found.program)
    };

    // 起動用のファイルがないときは、消した後の残りとみなす
    assert_eq!(find(&[&npm]), None);
    fs::write(npm.join("claude.cmd"), "").unwrap();
    assert_eq!(find(&[&npm]), Some(real.clone()));

    // PATH の順番を守る
    let exe = other.join("claude.exe");
    fs::write(&exe, "").unwrap();
    assert_eq!(find(&[&npm, &other]), Some(real.clone()));
    assert_eq!(find(&[&other, &npm]), Some(exe));

    // 利用者のフォルダは最後
    fs::write(make(r"home\.local\bin").join("claude.exe"), "").unwrap();
    assert_eq!(find(&[&npm]), Some(real.clone()));

    // 同じフォルダでは、Windows と同じく exe が先
    fs::write(npm.join("claude.exe"), "").unwrap();
    assert_eq!(find(&[&npm]), Some(npm.join("claude.exe")));
}
