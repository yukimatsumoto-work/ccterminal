//! 状態の知らせと通知。先に `npm run fake` で、試験用の代役をビルドする。

use ccterminal_lib::claude::{Claude, TIMEOUT};
use ccterminal_lib::contract::{Reason, SessionState, StartSession, State};
use ccterminal_lib::sessions::{Event, Place, Sessions, QUERY_WAIT};
use std::fs;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;
use tempfile::TempDir;

struct Test {
    root: TempDir,
    sessions: Sessions,
    events: Receiver<Event>,
}

impl Test {
    fn new(query_wait: Duration) -> Self {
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
            query_wait,
        };
        let (sender, events) = mpsc::channel();
        let screen = Box::new(move |event| drop(sender.send(event)));
        let sessions = Sessions::new(place, screen);
        Self {
            root,
            sessions,
            events,
        }
    }

    fn set(&self, name: &str, text: &str) {
        fs::write(self.root.path().join("claude").join(name), text).unwrap();
    }

    /// 開始し、`expected` が出力に現れるまで待つ。
    fn start(&self, expected: &str) -> u32 {
        let folder = self.root.path().join("備品貸出");
        fs::create_dir_all(&folder).unwrap();
        let (sender, receiver) = mpsc::channel::<Vec<u8>>();
        let request = StartSession {
            project_path: folder,
            cols: 80,
            rows: 24,
        };
        let output = Box::new(move |bytes| drop(sender.send(bytes)));
        let tab_id = self.sessions.start(request, output).unwrap().tab_id;
        let (ready, wait) = mpsc::channel();
        let sessions = self.sessions.clone();
        let expected = expected.to_owned();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            for part in receiver {
                if part.windows(4).any(|w| w == b"\x1b[6n") {
                    // 早すぎる返事は、受け取られないことがある
                    thread::sleep(Duration::from_millis(300));
                    let _ = sessions.write_input(tab_id, "\x1b[1;1R");
                }
                bytes.extend(part);
                sessions.ack(tab_id);
                if String::from_utf8_lossy(&bytes).contains(&expected) {
                    let _ = ready.send(());
                }
            }
        });
        wait.recv_timeout(Duration::from_secs(20)).unwrap();
        tab_id
    }

    fn input(&self, tab_id: u32, text: &str) {
        self.sessions.write_input(tab_id, text).unwrap();
    }

    /// 指定の件数まで待ち、その後に余分な知らせがないことも確かめる。
    fn events(&self, count: usize) -> Vec<Event> {
        let mut list = Vec::new();
        while list.len() < count {
            let event = self.events.recv_timeout(Duration::from_secs(10));
            list.push(event.unwrap_or_else(|_| panic!("{count}件のうち {list:?} だけ")));
        }
        let extra = self.events.recv_timeout(Duration::from_millis(500));
        assert!(extra.is_err(), "{list:?} の後に {extra:?}");
        list
    }
}

fn state(tab_id: u32, state: State, alive: bool, reason: Option<Reason>) -> Event {
    Event::SessionState(SessionState {
        tab_id,
        state,
        alive,
        reason,
    })
}

fn notice(tab_id: u32, state: &'static str) -> Event {
    Event::Notice {
        tab_id,
        project: "備品貸出".into(),
        session: format!("セッション {tab_id}"),
        state,
    }
}

#[test]
fn emits_on_change_only() {
    let test = Test::new(QUERY_WAIT);
    let tab = test.start("state=idle");
    // 開始の直後の idle では、状態が変わらない
    assert_eq!(test.events(0), []);

    let running = || state(tab, State::Running, true, None);
    let done = || state(tab, State::Done, true, None);
    test.input(tab, "work\r");
    assert_eq!(test.events(1), [running()]);
    // 中断は通知しない
    test.input(tab, "\x1b");
    assert_eq!(test.events(1), [done()]);

    test.input(tab, "ask\r");
    let waiting = state(tab, State::Waiting, true, None);
    assert_eq!(
        test.events(3),
        [running(), waiting, notice(tab, "入力待ち")]
    );
    test.input(tab, "1\r");
    assert_eq!(test.events(3), [running(), done(), notice(tab, "完了")]);

    test.input(tab, "error\r");
    let error = state(tab, State::Error, true, None);
    assert_eq!(
        test.events(3),
        [running(), error, notice(tab, "エラー・終了")]
    );
}

#[test]
fn abnormal_exit_notifies() {
    let test = Test::new(QUERY_WAIT);
    let (first, second) = (test.start("state=idle"), test.start("state=idle"));
    test.input(first, "exit 3\r");
    let ended = |tab| state(tab, State::Error, false, None);
    assert_eq!(
        test.events(2),
        [ended(first), notice(first, "エラー・終了")]
    );
    test.input(second, "exit 0\r");
    assert_eq!(test.events(1), [ended(second)]);
}

#[test]
fn self_close_is_silent() {
    let test = Test::new(QUERY_WAIT);
    let tab = test.start("state=idle");
    test.input(tab, "work\r");
    test.events(1);
    let running = || {
        let live = fs::read_dir(test.root.path().join("claude/live")).unwrap();
        let claude = fake(&test);
        (live.count(), claude.agents().unwrap().len())
    };
    assert_eq!(running(), (1, 1));
    test.sessions.stop(tab);
    assert_eq!(test.events(0), []);
    // 停止した CLI は、動作中の一覧に残らない
    assert_eq!(running().1, 0);
}

fn fake(test: &Test) -> Claude {
    Claude {
        program: Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/debug/examples/fake_claude.exe"),
        env: vec![(
            "FAKE_CLAUDE_DIR".into(),
            test.root.path().join("claude").into(),
        )],
        timeout: TIMEOUT,
    }
}

#[test]
fn late_query_is_none_then_recovers() {
    let test = Test::new(Duration::from_secs(1));
    test.set("query_delay_ms", "2500");
    let tab = test.start("state=idle");
    let late = state(tab, State::None, true, Some(Reason::Late));
    assert_eq!(test.events(2), [late, state(tab, State::Done, true, None)]);
}
