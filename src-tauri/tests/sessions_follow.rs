//! 会話の番号の追従。先に `npm run fake` で、試験用の代役をビルドする。

use ccterminal_lib::claude::{Claude, TIMEOUT};
use ccterminal_lib::contract::StartSession;
use ccterminal_lib::sessions::{Place, Sessions, QUERY_WAIT};
use ccterminal_lib::store::{Loaded, Session, Store};
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use std::{fs, thread};
use tempfile::TempDir;

struct Test {
    root: TempDir,
    sessions: Sessions,
}

struct Tab {
    id: u32,
    text: Arc<Mutex<String>>,
}

/// 条件に合うまで待つ。
fn wait<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let limit = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(Instant::now() < limit, "待っても変わらない: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

impl Test {
    fn new() -> Self {
        let root = TempDir::new().unwrap();
        let home = root.path().join("claude");
        fs::create_dir(&home).unwrap();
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
        let sessions = Sessions::new(place, Box::new(|_| {}));
        Self { root, sessions }
    }

    fn set(&self, name: &str, text: &str) {
        fs::write(self.root.path().join("claude").join(name), text).unwrap();
    }

    fn start(&self) -> Tab {
        let (sender, receiver) = mpsc::channel::<Vec<u8>>();
        let request = StartSession {
            project_path: self.root.path().into(),
            cols: 80,
            rows: 24,
        };
        let output = Box::new(move |bytes| drop(sender.send(bytes)));
        let id = self.sessions.start(request, output).unwrap().tab_id;
        let text = Arc::new(Mutex::new(String::new()));
        let (sessions, all) = (self.sessions.clone(), text.clone());
        thread::spawn(move || {
            let mut bytes = Vec::new();
            for part in receiver {
                if part.windows(4).any(|w| w == b"\x1b[6n") {
                    // 早すぎる返事は、受け取られないことがある
                    thread::sleep(Duration::from_millis(300));
                    let _ = sessions.write_input(id, "\x1b[1;1R");
                }
                bytes.extend(part);
                *all.lock().unwrap() = String::from_utf8_lossy(&bytes).into_owned();
                sessions.ack(id);
            }
        });
        let tab = Tab { id, text };
        tab.wait("state=idle");
        tab
    }

    fn input(&self, tab: &Tab, text: &str) {
        self.sessions.write_input(tab.id, text).unwrap();
    }

    fn saved(&self) -> Vec<Session> {
        match Store::new(self.root.path().join("settings")).load() {
            Loaded::Ok(settings) => settings.projects[0].sessions.clone(),
            other => panic!("{other:?}"),
        }
    }

    /// 動作中の一覧を確認した、開始と終了の時刻。
    fn asked(&self) -> Vec<(u128, u128)> {
        let log = fs::read_to_string(self.root.path().join("claude/agents.log"));
        let log = log.unwrap_or_default();
        log.lines()
            .map(|line| {
                let (start, end) = line.split_once(' ').unwrap();
                (start.parse().unwrap(), end.parse().unwrap())
            })
            .collect()
    }
}

impl Tab {
    fn wait(&self, expected: &str) -> String {
        wait(expected, || {
            let text = self.text.lock().unwrap();
            text.contains(expected).then(|| text.clone())
        })
    }
}

#[test]
fn follows_after_done() {
    let test = Test::new();
    let tab = test.start();
    let first = test.saved().remove(0);
    assert!(!first.has_conversation);

    // 最初の応答で、会話ありになる
    test.input(&tab, "一つ目\r");
    let session = wait("会話の有無", || {
        test.saved().pop().filter(|s| s.has_conversation)
    });
    assert_eq!(session.conversation_id, first.conversation_id);

    // 番号が変わったことは、次の応答の完了で分かる
    test.input(&tab, "/clear\r");
    let text = tab.wait("消去: ");
    let at = text.rfind("消去: ").unwrap() + "消去: ".len();
    let new = wait("新しい番号", || {
        let text = tab.text.lock().unwrap();
        text.get(at..at + 36).map(str::to_owned)
    });
    test.input(&tab, "二つ目\r");
    let session = wait("番号の変化", || {
        let session = test.saved().pop()?;
        (session.conversation_id != first.conversation_id).then_some(session)
    });
    assert_eq!(
        (session.conversation_id, session.has_conversation),
        (new, true)
    );
}

#[test]
fn agents_single_flight() {
    let test = Test::new();
    let tabs = [test.start(), test.start(), test.start()];
    test.set("agents_delay_ms", "500");
    for round in 0..3 {
        for tab in &tabs {
            test.input(tab, &format!("{round}\r"));
        }
        thread::sleep(Duration::from_millis(100));
    }
    // 9回の完了を、実行中の1回と、次の1回にまとめる
    wait("会話の有無", || {
        test.saved()
            .iter()
            .all(|s| s.has_conversation)
            .then_some(())
    });
    thread::sleep(Duration::from_millis(1500));
    let asked = test.asked();
    assert!((1..=3).contains(&asked.len()), "{asked:?}");
    for pair in asked.windows(2) {
        assert!(pair[0].1 <= pair[1].0, "同時に確認した: {asked:?}");
    }
}

#[test]
fn keeps_id_without_match() {
    for unavailable in [true, false] {
        let test = Test::new();
        let tab = test.start();
        let before = test.saved().remove(0).conversation_id;
        if unavailable {
            test.set("agents_fail", "");
        } else {
            // 一覧に、このセッションの行がない
            fs::remove_dir_all(test.root.path().join("claude/live")).unwrap();
        }
        test.input(&tab, "一つ目\r");
        let session = wait("会話の有無", || {
            test.saved().pop().filter(|s| s.has_conversation)
        });
        assert_eq!(session.conversation_id, before);
    }
}
