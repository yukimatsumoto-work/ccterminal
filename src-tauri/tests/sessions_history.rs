//! フォルダの履歴の一覧と、履歴からの再開。先に `npm run fake` で、試験用の代役をビルドする。

use ccterminal_lib::claude::{Claude, TIMEOUT};
use ccterminal_lib::contract::{
    Error, HistoryItem, Mode, OpenResult, OpenSavedSession, Opened, Source, Target,
};
use ccterminal_lib::sessions::{Place, Sessions, QUERY_WAIT};
use ccterminal_lib::store::{ClosedSession, Layout, Project, Session, Settings, Store};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::{fs, process};
use tempfile::TempDir;

const NAMED: &str = "11111111-1111-4111-8111-111111111111";
const UNNAMED: &str = "22222222-2222-4222-8222-222222222222";
const OPEN: &str = "33333333-3333-4333-8333-333333333333";
const CLOSED: &str = "44444444-4444-4444-8444-444444444444";
const PROMPT: &str = "棚卸しの手順を<b>まとめて</b>";

struct Test {
    root: TempDir,
    folder: PathBuf,
    sessions: Sessions,
}

impl Test {
    /// 名前のある会話、名前のない会話、開いている会話、このアプリで閉じた会話の順に新しい。
    fn new() -> Self {
        let root = TempDir::new().unwrap();
        let folder = root.path().join("備品貸出");
        fs::create_dir(&folder).unwrap();
        let home = root.path().join("claude");
        let settings = Settings {
            active_project: Some(0),
            projects: vec![Project {
                path: folder.clone(),
                name: "備品貸出".into(),
                sessions: vec![Session {
                    conversation_id: OPEN.into(),
                    name: "セッション 1".into(),
                    has_conversation: true,
                }],
                layout: Layout {
                    panes: vec![OPEN.into()],
                    active: OPEN.into(),
                    col_ratio: 0.5,
                    row_ratio: 0.5,
                },
            }],
            closed_sessions: vec![ClosedSession {
                conversation_id: CLOSED.into(),
                name: "付けた名前".into(),
                project_name: "備品貸出".into(),
                project_path: folder.clone(),
                closed_at: "2999-01-01T00:00:00+09:00".into(),
            }],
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
        let test = Self {
            root,
            folder,
            sessions,
        };
        test.write(
            NAMED,
            4,
            json!({"aiTitle": "画面修正", "lastPrompt": PROMPT}),
        );
        test.write(UNNAMED, 3, json!({"lastPrompt": PROMPT}));
        test.write(OPEN, 2, json!({"aiTitle": "開いている会話"}));
        test.write(CLOSED, 1, json!({"aiTitle": "自動の名前"}));
        test
    }

    fn write(&self, id: &str, hour: u32, last: Value) {
        let place = self.root.path().join("claude/projects/x");
        fs::create_dir_all(&place).unwrap();
        let first =
            json!({"cwd": self.folder, "timestamp": format!("2026-12-29T{hour:02}:00:00Z")});
        fs::write(
            place.join(format!("{id}.jsonl")),
            format!("{first}\n{last}\n"),
        )
        .unwrap();
    }

    fn list(&self) -> Vec<HistoryItem> {
        self.sessions.history(&self.folder)
    }

    fn open(&self, id: &str, allow_fork: bool) -> Result<Opened, Error> {
        let request = OpenSavedSession {
            source: Source::History,
            target_id: Target::Conversation(id.into()),
            allow_fork,
            cols: 80,
            rows: 24,
        };
        self.sessions.open(request, Box::new(|_| {}))
    }

    /// ほかのターミナルで開いている状態にする。
    fn open_elsewhere(&self, id: &str) {
        let live = self.root.path().join("claude/live");
        fs::create_dir_all(&live).unwrap();
        let row = json!({"pid": process::id(), "sessionId": id}).to_string();
        fs::write(live.join(format!("{id}.json")), row).unwrap();
    }

    /// 設定ファイルの中身と、そのままの文字。
    fn saved(&self) -> (Value, String) {
        let text = fs::read_to_string(self.root.path().join("settings/settings.json")).unwrap();
        (serde_json::from_str(&text).unwrap(), text)
    }
}

#[test]
fn list_history_items() {
    let test = Test::new();
    let item = |id: &str, name: Option<&str>, last_prompt: Option<&str>, hour: u32| HistoryItem {
        conversation_id: id.into(),
        name: name.map(Into::into),
        last_prompt: last_prompt.map(Into::into),
        last_used: format!("2026-12-29T{hour:02}:00:00Z"),
    };
    // 開いている会話は除く。閉じた会話は、このアプリでの名前
    let expected = [
        item(NAMED, Some("画面修正"), None, 4),
        item(UNNAMED, None, Some(PROMPT), 3),
        item(CLOSED, Some("付けた名前"), None, 1),
    ];
    assert_eq!(test.list(), expected);
    assert!(test.sessions.history(test.root.path()).is_empty());
}

#[test]
fn open_history_resumes() {
    let test = Test::new();
    test.list();
    // 名前のある会話、名前のない会話、このアプリで閉じた会話
    let cases = [
        (NAMED, "画面修正"),
        (UNNAMED, "セッション 2"),
        (CLOSED, "付けた名前"),
    ];
    for (at, (id, name)) in cases.into_iter().enumerate() {
        let opened = test.open(id, false).unwrap();
        assert_eq!(
            (opened.result, opened.mode),
            (OpenResult::Started, Some(Mode::Resumed))
        );
        assert_eq!(opened.name.as_deref(), Some(name));
        let (saved, text) = test.saved();
        let session = &saved["projects"][0]["sessions"][at + 1];
        assert_eq!(session["conversation_id"], id);
        assert_eq!(session["name"], name);
        assert_eq!(session["has_conversation"], true);
        // 最後の指示の文は、保存しない
        assert!(!text.contains("棚卸し"), "{text}");
    }
    let (saved, _) = test.saved();
    assert_eq!(saved["projects"].as_array().unwrap().len(), 1);
    assert_eq!(saved["closed_sessions"], json!([]));
    assert!(test.list().is_empty());
}

#[test]
fn open_history_forks() {
    let test = Test::new();
    test.list();
    let before = test.saved().1;
    for (id, name) in [(NAMED, "画面修正（分岐）"), (UNNAMED, "セッション 2")] {
        test.open_elsewhere(id);
        let asked = test.open(id, false).unwrap();
        assert_eq!(asked.result, OpenResult::OpenElsewhere);
        if id == NAMED {
            assert_eq!(test.saved().1, before);
        }
        let opened = test.open(id, true).unwrap();
        assert_eq!(opened.mode, Some(Mode::Forked));
        assert_eq!(opened.name.as_deref(), Some(name));
    }
    let (saved, text) = test.saved();
    let sessions = saved["projects"][0]["sessions"].as_array().unwrap();
    assert!(sessions
        .iter()
        .all(|s| s["conversation_id"] != NAMED && s["conversation_id"] != UNNAMED));
    assert!(!text.contains("棚卸し"), "{text}");
}

#[test]
fn open_history_refused() {
    let test = Test::new();
    let before = test.saved().1;
    // 履歴として表示していない番号は、受け付けない
    assert_eq!(test.open(NAMED, true), Err(Error::RecordMissing));
    test.list();
    assert_eq!(test.open(OPEN, true), Err(Error::RecordMissing));
    assert_eq!(test.open("--help", true), Err(Error::RecordMissing));
    // 表示した後に、記録が消えた
    let record = format!("claude/projects/x/{NAMED}.jsonl");
    fs::remove_file(test.root.path().join(record)).unwrap();
    assert_eq!(test.open(NAMED, false), Err(Error::RecordMissing));
    assert_eq!(test.saved().1, before);
    // 表示した後に、フォルダがなくなった
    fs::remove_dir(&test.folder).unwrap();
    assert_eq!(test.open(UNNAMED, false), Err(Error::FolderNotFound));
    assert_eq!(test.saved().1, before);
}
