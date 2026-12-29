//! 保存したセッションの再開。先に `npm run fake` で、試験用の代役をビルドする。

use ccterminal_lib::claude::{Claude, TIMEOUT};
use ccterminal_lib::contract::{
    Error, Mode, OpenNotice, OpenResult, OpenSavedSession, Opened, Source, Target,
};
use ccterminal_lib::sessions::{Place, Sessions, QUERY_WAIT};
use ccterminal_lib::store::{ClosedSession, Layout, Loaded, Project, Session, Settings, Store};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use std::{fs, process, thread};
use tempfile::TempDir;

const ID: &str = "11111111-1111-4111-8111-111111111111";
const OTHER: &str = "22222222-2222-4222-8222-222222222222";

/// 会話の記録と、ほかのターミナルの状況。
#[derive(Clone, Copy, PartialEq)]
enum Condition {
    Found,
    Missing,
    Unknown,
    Elsewhere,
}

struct Test {
    root: TempDir,
    sessions: Sessions,
}

impl Test {
    /// 復元と開き直しでは1つ目のセッション、一覧からの再開では閉じたセッションを対象にする。
    fn new(source: Source, condition: Condition, has_conversation: bool) -> Self {
        let root = TempDir::new().unwrap();
        let folder = root.path().join("備品貸出");
        let home = root.path().join("claude");
        fs::create_dir(&folder).unwrap();
        fs::create_dir_all(home.join("live")).unwrap();
        if condition != Condition::Unknown {
            let records = home.join("projects/x");
            fs::create_dir_all(&records).unwrap();
            if condition != Condition::Missing {
                fs::write(records.join(format!("{ID}.jsonl")), "").unwrap();
            }
        }
        if condition == Condition::Elsewhere {
            let row = format!(r#"{{"pid":{},"sessionId":"{ID}"}}"#, process::id());
            fs::write(home.join("live/other.json"), row).unwrap();
        }

        let closed = source == Source::Closed;
        let session = |id: &str, name: &str| Session {
            conversation_id: id.into(),
            name: name.into(),
            has_conversation,
        };
        let id = if closed { OTHER } else { ID };
        let settings = Settings {
            active_project: Some(0),
            projects: vec![Project {
                path: folder.clone(),
                name: "備品貸出".into(),
                sessions: vec![session(
                    id,
                    if closed {
                        "別の会話"
                    } else {
                        "画面修正"
                    },
                )],
                layout: Layout {
                    panes: vec![id.into()],
                    active: id.into(),
                    col_ratio: 0.5,
                    row_ratio: 0.5,
                },
            }],
            closed_sessions: closed
                .then(|| ClosedSession {
                    conversation_id: ID.into(),
                    name: "画面修正".into(),
                    project_name: "備品貸出".into(),
                    project_path: folder,
                    closed_at: "2999-01-01T00:00:00+09:00".into(),
                })
                .into_iter()
                .collect(),
            ..Settings::default()
        };
        let place = root.path().join("settings");
        Store::new(&place).save(&settings).unwrap();

        let claude = Claude {
            program: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target/debug/examples/fake_claude.exe"),
            env: vec![("FAKE_CLAUDE_DIR".into(), home.clone().into())],
            timeout: TIMEOUT,
        };
        let place = Place {
            settings: place,
            records: home.join("projects"),
            claude: Box::new(move || Some(claude.clone())),
            query_wait: QUERY_WAIT,
        };
        let sessions = Sessions::new(place, Box::new(|_| {}));
        sessions.load();
        Self { root, sessions }
    }

    fn open(&self, source: Source, allow_fork: bool) -> (Result<Opened, Error>, Receiver<Vec<u8>>) {
        let (sender, output) = mpsc::channel();
        let request = OpenSavedSession {
            source,
            target_id: match source {
                Source::Closed => Target::Conversation(ID.into()),
                _ => Target::Tab(1),
            },
            allow_fork,
            cols: 80,
            rows: 24,
        };
        let output_to = Box::new(move |bytes| drop(sender.send(bytes)));
        (self.sessions.open(request, output_to), output)
    }

    fn saved(&self) -> Settings {
        match Store::new(self.root.path().join("settings")).load() {
            Loaded::Ok(settings) => settings,
            other => panic!("{other:?}"),
        }
    }

    /// 端末としての返事をしながら、`expected` が現れるまでの出力を返す。
    fn show(&self, tab_id: u32, output: &Receiver<Vec<u8>>, expected: &str) -> String {
        let mut bytes = Vec::new();
        let limit = Instant::now() + Duration::from_secs(20);
        loop {
            let left = limit.saturating_duration_since(Instant::now());
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let part = output.recv_timeout(left);
            let part = part.unwrap_or_else(|_| panic!("「{expected}」が届かない: {text}"));
            if part.windows(4).any(|w| w == b"\x1b[6n") {
                // 早すぎる返事は、受け取られないことがある
                thread::sleep(Duration::from_millis(300));
                let _ = self.sessions.write_input(tab_id, "\x1b[1;1R");
            }
            bytes.extend(part);
            self.sessions.ack(tab_id);
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if text.contains(expected) {
                return text;
            }
        }
    }
}

const SOURCES: [Source; 3] = [Source::Restore, Source::Closed, Source::Ended];

#[test]
fn open_by_source() {
    use Condition::*;
    // 会話の記録、会話の有無、場面ごとの開始のしかた。一覧に入らない組み合わせは None
    let table = [
        (Found, true, [Some(Mode::Resumed); 3]),
        (Missing, true, [Some(Mode::New), None, Some(Mode::New)]),
        (Missing, false, [Some(Mode::New), None, Some(Mode::New)]),
        (Unknown, true, [Some(Mode::Resumed); 3]),
        (Elsewhere, true, [Some(Mode::Forked); 3]),
    ];
    for (condition, has_conversation, modes) in table {
        for (source, mode) in SOURCES.into_iter().zip(modes) {
            let Some(mode) = mode else { continue };
            let test = Test::new(source, condition, has_conversation);
            let opened = test.open(source, true).0.unwrap();
            assert_eq!(
                (opened.result, opened.mode),
                (OpenResult::Started, Some(mode))
            );
            let missing = condition == Missing && has_conversation;
            assert_eq!(opened.notice, missing.then_some(OpenNotice::RecordMissing));
            let name = match mode {
                Mode::Forked => "画面修正（分岐）",
                _ => "画面修正",
            };
            assert_eq!(opened.name.as_deref(), Some(name));

            let saved = test.saved();
            let project = &saved.projects[0];
            let session = project.sessions.last().unwrap();
            assert_eq!(session.name, name);
            assert_eq!(session.conversation_id == ID, mode == Mode::Resumed);
            assert_eq!(session.has_conversation, mode == Mode::Resumed);
            if source == Source::Closed {
                assert_eq!((opened.tab_id, project.sessions.len()), (Some(2), 2));
                // 分岐したときの元の会話は、一覧に残る
                assert_eq!(saved.closed_sessions.len(), (mode == Mode::Forked) as usize);
            } else {
                assert_eq!((opened.tab_id, project.sessions.len()), (Some(1), 1));
                // 番号が変わっても、分割の配置は同じセッションを指す
                assert_eq!(project.layout.panes, [session.conversation_id.as_str()]);
                assert_eq!(project.layout.active, session.conversation_id);
            }
        }
    }
}

#[test]
fn arguments_reach_cli() {
    let test = Test::new(Source::Restore, Condition::Found, true);
    let output = test.open(Source::Restore, true).1;
    test.show(1, &output, &format!("再開: {ID}"));

    let test = Test::new(Source::Restore, Condition::Elsewhere, true);
    let output = test.open(Source::Restore, true).1;
    let id = test.saved().projects[0].sessions[0].conversation_id.clone();
    test.show(1, &output, &format!("分岐: {id}"));
}

#[test]
fn open_elsewhere_needs_consent() {
    for source in [Source::Closed, Source::Ended] {
        let test = Test::new(source, Condition::Elsewhere, true);
        let before = test.saved();
        let opened = test.open(source, false).0.unwrap();
        assert_eq!(opened.result, OpenResult::OpenElsewhere);
        assert_eq!((opened.mode, opened.tab_id), (None, None));
        assert_eq!(test.saved(), before);
    }
}

#[test]
fn record_missing_removes_row() {
    let test = Test::new(Source::Closed, Condition::Missing, true);
    let result = test.open(Source::Closed, false).0;
    assert_eq!(result, Err(Error::RecordMissing));
    let saved = test.saved();
    assert!(saved.closed_sessions.is_empty());
    assert_eq!(saved.projects[0].sessions.len(), 1);
}

#[test]
fn retry_new_once() {
    let test = Test::new(Source::Restore, Condition::Unknown, false);
    let (opened, output) = test.open(Source::Restore, true);
    assert_eq!(opened.unwrap().mode, Some(Mode::Resumed));
    let text = test.show(1, &output, "state=idle");
    assert!(text.contains("No conversation found"), "{text}");
    let session = &test.saved().projects[0].sessions[0];
    assert_ne!(session.conversation_id, ID);
    assert!(text.contains(&format!("開始: {}", session.conversation_id)));
    assert_eq!(
        (session.name.as_str(), session.has_conversation),
        ("画面修正", false)
    );

    // 会話があったセッションは、新しい会話に置き換えない
    let test = Test::new(Source::Restore, Condition::Unknown, true);
    let output = test.open(Source::Restore, true).1;
    test.show(1, &output, "No conversation found");
    thread::sleep(Duration::from_millis(500));
    assert_eq!(test.saved().projects[0].sessions[0].conversation_id, ID);
    assert_eq!(test.sessions.write_input(1, "a"), Err(Error::SessionEnded));
}

#[test]
fn folder_missing_keeps_row() {
    for source in SOURCES {
        let test = Test::new(source, Condition::Found, true);
        let folder: PathBuf = test.root.path().join("備品貸出");
        fs::remove_dir(folder).unwrap();
        let before = test.saved();
        assert_eq!(test.open(source, true).0, Err(Error::FolderNotFound));
        assert_eq!(test.saved(), before);
    }
}

#[test]
fn restore_asks_cli_once() {
    let test = Test::new(Source::Restore, Condition::Found, true);
    for _ in 0..3 {
        test.open(Source::Restore, true).0.unwrap();
    }
    let log = fs::read_to_string(test.root.path().join("claude/agents.log")).unwrap();
    assert_eq!(log.lines().count(), 1);
}
