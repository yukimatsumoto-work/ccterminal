//! セッションとアプリの終了。先に `npm run fake` で、試験用の代役をビルドする。

use ccterminal_lib::claude::{Claude, TIMEOUT};
use ccterminal_lib::contract::{LoadResult, Mode, OpenSavedSession, Source, StartSession, Target};
use ccterminal_lib::sessions::{Event, Place, Sessions, QUERY_WAIT};
use ccterminal_lib::store::{ClosedSession, Loaded, Settings, Store};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};

struct Test {
    root: TempDir,
    claude: Claude,
    sessions: Sessions,
    events: Receiver<Event>,
}

struct Tab {
    id: u32,
    text: Arc<Mutex<String>>,
}

impl Tab {
    fn wait(&self, expected: &str) -> String {
        let limit = Instant::now() + Duration::from_secs(20);
        loop {
            let text = self.text.lock().unwrap().clone();
            if text.contains(expected) {
                return text;
            }
            assert!(Instant::now() < limit, "「{expected}」が届かない: {text}");
            thread::sleep(Duration::from_millis(20));
        }
    }
}

fn read(settings: &Path) -> Settings {
    match Store::new(settings).load() {
        Loaded::Ok(settings) => settings,
        other => panic!("{other:?}"),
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
        let found = claude.clone();
        let place = Place {
            settings: root.path().join("settings"),
            records: home.join("projects"),
            claude: Box::new(move || Some(found.clone())),
            query_wait: QUERY_WAIT,
        };
        let (sender, events) = mpsc::channel();
        let screen = Box::new(move |event| drop(sender.send(event)));
        let sessions = Sessions::new(place, screen);
        Self {
            root,
            claude,
            sessions,
            events,
        }
    }

    fn settings(&self) -> PathBuf {
        self.root.path().join("settings")
    }

    /// 開始し、`lines` を順に入力して、応答の完了を待つ。
    fn start(&self, lines: &[&str]) -> Tab {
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
        for line in lines {
            self.sessions.write_input(id, &format!("{line}\r")).unwrap();
            tab.wait(&format!("受信: {line}"));
        }
        tab
    }

    /// すべての CLI の終了を待ち、その時点の保存データを返す。
    fn saved_at_stop(&self) -> JoinHandle<Settings> {
        let agents = self.claude.agents().unwrap();
        assert!(!agents.is_empty());
        let settings = self.settings();
        let handles: Vec<_> = agents
            .iter()
            .map(|agent| unsafe {
                let handle = OpenProcess(PROCESS_SYNCHRONIZE, false, agent.pid).unwrap();
                handle.0 as usize
            })
            .collect();
        thread::spawn(move || {
            for handle in handles {
                let handle = windows::Win32::Foundation::HANDLE(handle as *mut _);
                unsafe {
                    assert_eq!(WaitForSingleObject(handle, 20_000), WAIT_OBJECT_0);
                    CloseHandle(handle).unwrap();
                }
            }
            read(&settings)
        })
    }
}

#[test]
fn save_then_stop() {
    let test = Test::new();
    let tab = test.start(&["一つ目"]);
    let id = read(&test.settings()).projects[0].sessions[0]
        .conversation_id
        .clone();
    let stopped = test.saved_at_stop();
    assert!(test.sessions.close(tab.id).listed);
    // CLI が止まった時点で、保存は終わっている
    let saved = stopped.join().unwrap();
    assert!(saved.projects.is_empty());
    let row = &saved.closed_sessions[0];
    assert_eq!(
        (&row.conversation_id, row.name.as_str()),
        (&id, "セッション 1")
    );
    assert_eq!(row.project_path, test.root.path());
    assert!(test.sessions.load().projects.is_empty());
}

#[test]
fn empty_not_listed() {
    let test = Test::new();
    let (first, second) = (test.start(&[]), test.start(&[]));
    assert!(!test.sessions.close(first.id).listed);
    let saved = read(&test.settings());
    assert!(saved.closed_sessions.is_empty());
    // 閉じたセッションを指していた分割の配置は、残りのセッションに変わる
    let project = &saved.projects[0];
    assert_eq!(project.sessions.len(), 1);
    assert_eq!(project.layout.active, project.sessions[0].conversation_id);
    assert!(!test.sessions.close(second.id).listed);
    assert!(!test.sessions.close(99).listed);
}

#[test]
fn closed_newest_first() {
    let test = Test::new();
    let old = ClosedSession {
        conversation_id: "33333333-3333-4333-8333-333333333333".into(),
        name: "古い会話".into(),
        project_name: "甲".into(),
        project_path: r"C:\work\甲".into(),
        closed_at: "2026-12-01T00:00:00+09:00".into(),
    };
    let settings = Settings {
        closed_sessions: vec![old],
        ..Settings::default()
    };
    Store::new(test.settings()).save(&settings).unwrap();
    test.sessions.load();
    let (first, second) = (test.start(&["a"]), test.start(&["b"]));
    test.sessions.close(second.id);
    thread::sleep(Duration::from_millis(1100));
    test.sessions.close(first.id);
    let items = test.sessions.closed_sessions();
    let names: Vec<_> = items.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names[..2], ["セッション 1", "セッション 2"]);
}

#[test]
fn stops_even_if_save_fails() {
    let test = Test::new();
    let tab = test.start(&["一つ目"]);
    let stopped = test.saved_at_stop();
    // 応答の後の保存が、同じ名前のファイルを書いている間は、終わるのを待つ
    let obstacle = test.settings().join("settings.json.tmp");
    let limit = Instant::now() + Duration::from_secs(5);
    while let Err(error) = fs::create_dir(&obstacle) {
        assert!(Instant::now() < limit, "{error}");
        thread::sleep(Duration::from_millis(1));
    }
    assert!(test.sessions.close(tab.id).listed);
    // 元の設定ファイルは残る
    assert_eq!(stopped.join().unwrap().projects.len(), 1);
    let failed = |event: &Event| matches!(event, Event::SaveFailed(_));
    assert_eq!(test.events.try_iter().filter(failed).count(), 1);
}

#[test]
fn exit_saves_current_ids() {
    let test = Test::new();
    let cleared = test.start(&["一つ目"]);
    test.start(&[]);
    // 応答の完了がない `/clear` の後の番号も、終了のときに確認する
    test.sessions.write_input(cleared.id, "/clear\r").unwrap();
    let text = cleared.wait("消去: ");
    let at = text.rfind("消去: ").unwrap() + "消去: ".len();
    thread::sleep(Duration::from_millis(200));
    let id = cleared.text.lock().unwrap()[at..at + 36].to_owned();

    let stopped = test.saved_at_stop();
    test.sessions.exit();
    let saved = stopped.join().unwrap();
    let sessions = &saved.projects[0].sessions;
    assert_eq!((sessions.len(), &sessions[0].conversation_id), (2, &id));
    assert!(saved.closed_sessions.is_empty());
    assert!(test.claude.agents().unwrap().is_empty());
    let notices = test.events.try_iter();
    assert_eq!(
        notices
            .filter(|e| matches!(e, Event::Notice { state, .. } if *state != "完了"))
            .count(),
        0
    );
}

#[test]
fn reload_stops_cli() {
    let test = Test::new();
    test.start(&["一つ目"]);
    test.start(&["二つ目"]);
    let before = read(&test.settings()).projects;
    let open = |tab_id| {
        let request = OpenSavedSession {
            source: Source::Restore,
            target_id: Target::Tab(tab_id),
            allow_fork: true,
            cols: 80,
            rows: 24,
        };
        test.sessions.open(request, Box::new(|_| {})).unwrap()
    };
    // 続けて再読み込みされても、同じ会話が1件ずつ動く
    for _ in 0..2 {
        let view = test.sessions.load();
        assert_eq!(view.result, LoadResult::Ok);
        assert!(test.claude.agents().unwrap().is_empty());
        let sessions = &view.projects[0].sessions;
        assert_eq!(sessions.len(), 2);
        for session in sessions {
            let opened = open(session.tab_id);
            assert_eq!(opened.mode, Some(Mode::Resumed));
            assert_eq!(opened.name.as_ref(), Some(&session.name));
        }
        let limit = Instant::now() + Duration::from_secs(10);
        while test.claude.agents().unwrap().len() < 2 {
            assert!(Instant::now() < limit);
            thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(test.claude.agents().unwrap().len(), 2);
    }
    let after = read(&test.settings()).projects;
    let ids = |projects: &[ccterminal_lib::store::Project]| {
        let sessions = projects[0].sessions.iter();
        sessions
            .map(|s| s.conversation_id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&after), ids(&before));
}
