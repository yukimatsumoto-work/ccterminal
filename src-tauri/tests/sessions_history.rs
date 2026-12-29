//! フォルダの履歴の一覧と、履歴からの再開。先に `npm run fake` で、試験用の代役をビルドする。

use ccterminal_lib::claude::{Claude, TIMEOUT};
use ccterminal_lib::contract::HistoryItem;
use ccterminal_lib::sessions::{Place, Sessions, QUERY_WAIT};
use ccterminal_lib::store::{ClosedSession, Layout, Project, Session, Settings, Store};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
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
