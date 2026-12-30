//! セッションの開始。先に `npm run fake` で、試験用の代役をビルドする。

use ccterminal_lib::claude::{Claude, TIMEOUT};
use ccterminal_lib::contract::{Error, Reason, StartSession, Started, State};
use ccterminal_lib::sessions::{Event, Place, Sessions, QUERY_WAIT};
use ccterminal_lib::store::{Loaded, Settings, Store};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use tempfile::TempDir;

struct Test {
    root: TempDir,
    sessions: Sessions,
    events: Receiver<Event>,
}

impl Test {
    fn new(program: Option<PathBuf>) -> Self {
        let root = TempDir::new().unwrap();
        let home = root.path().join("claude");
        fs::create_dir(&home).unwrap();
        let (sender, events) = mpsc::channel();
        let env = vec![("FAKE_CLAUDE_DIR".into(), home.clone().into())];
        let claude = program.map(|program| Claude {
            program,
            env,
            timeout: TIMEOUT,
        });
        let place = Place {
            settings: root.path().join("settings"),
            records: home.join("projects"),
            claude: Box::new(move || claude.clone()),
            query_wait: QUERY_WAIT,
        };
        let screen = Box::new(move |event| drop(sender.send(event)));
        let sessions = Sessions::new(place, screen);
        sessions.load();
        Self {
            root,
            sessions,
            events,
        }
    }

    fn folder(&self, name: &str) -> PathBuf {
        let folder = self.root.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn start(&self, folder: &Path) -> Result<Started, Error> {
        let request = StartSession {
            project_path: folder.into(),
            cols: 80,
            rows: 24,
        };
        self.sessions.start(request, Box::new(|_| {}))
    }

    fn saved(&self) -> Option<Settings> {
        match Store::new(self.root.path().join("settings")).load() {
            Loaded::Ok(settings) => Some(settings),
            Loaded::None => None,
            Loaded::Broken(name) => panic!("{name:?}"),
        }
    }
}

fn fake() -> Option<PathBuf> {
    Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/examples/fake_claude.exe"))
}

#[test]
fn saved_after_spawn() {
    let test = Test::new(fake());
    let tool = test.folder("備品 貸出");
    let first = test.start(&tool).unwrap();
    assert_eq!((first.tab_id, first.name.as_str()), (1, "セッション 1"));
    assert_eq!((first.state, first.reason), (State::Done, None));

    let saved = test.saved().unwrap();
    assert_eq!(saved.active_project, Some(0));
    let project = &saved.projects[0];
    assert_eq!(
        (project.path.as_path(), project.name.as_str()),
        (tool.as_path(), "備品 貸出")
    );
    assert!(!project.sessions[0].has_conversation);
    let id = &project.sessions[0].conversation_id;
    assert_eq!(
        (&project.layout.panes, &project.layout.active),
        (&vec![id.clone()], id)
    );

    // 同じフォルダは、書き方が違っても同じプロジェクト
    let same = PathBuf::from(tool.to_str().unwrap().to_uppercase());
    assert_eq!(test.start(&same).unwrap().name, "セッション 2");
    let other = test.start(&test.folder("勤怠")).unwrap();
    assert_eq!((other.tab_id, other.name.as_str()), (3, "セッション 1"));
    let saved = test.saved().unwrap();
    let counts: Vec<_> = saved.projects.iter().map(|p| p.sessions.len()).collect();
    assert_eq!(counts, [2, 1]);
    let sessions = saved.projects.iter().flat_map(|p| &p.sessions);
    let ids: BTreeSet<_> = sessions.map(|s| &s.conversation_id).collect();
    assert_eq!(ids.len(), 3);
    assert_eq!(test.events.try_iter().count(), 0);
}

#[test]
fn start_errors() {
    let test = Test::new(fake());
    let missing = test.root.path().join("ない");
    assert_eq!(test.start(&missing), Err(Error::FolderNotFound));

    let denied = test.folder("閲覧不可");
    let icacls = |args: &[&str]| {
        let status = Command::new("icacls").arg(&denied).args(args).output();
        assert!(status.unwrap().status.success());
    };
    icacls(&["/deny", "*S-1-1-0:(RD)"]);
    let result = test.start(&denied);
    icacls(&["/remove:d", "*S-1-1-0"]);
    assert_eq!(result, Err(Error::FolderDenied));
    assert_eq!(test.saved(), None);

    let test = Test::new(None);
    let folder = test.folder("作業");
    assert_eq!(test.start(&folder), Err(Error::CliNotFound));

    // 実行できないファイル
    let broken = test.root.path().join("claude.exe");
    fs::write(&broken, "プログラムではない").unwrap();
    let test = Test::new(Some(broken));
    let folder = test.folder("作業");
    assert_eq!(test.start(&folder), Err(Error::SpawnFailed));
    // 起動に失敗したときは、保存しない
    assert_eq!(test.saved(), None);
}

#[test]
fn old_version_is_none() {
    let test = Test::new(fake());
    let version = test.root.path().join("claude/version.txt");
    fs::write(version, "2.1.294 (Claude Code)").unwrap();
    let started = test.start(&test.folder("作業")).unwrap();
    assert_eq!(
        (started.state, started.reason),
        (State::None, Some(Reason::Old))
    );
}

#[test]
fn only_open_projects() {
    let test = Test::new(fake());
    let (opened, other) = (test.folder("備品貸出"), test.folder("ほか"));
    fs::create_dir(opened.join("中")).unwrap();
    assert!(!test.sessions.has_project(&opened));

    let started = test.start(&opened).unwrap();
    assert!(test.sessions.has_project(&opened));
    // 中と外のフォルダは、開いているプロジェクトではない
    for folder in [
        &opened.join("中"),
        &opened.join(".."),
        test.root.path(),
        &other,
    ] {
        assert!(!test.sessions.has_project(folder), "{}", folder.display());
    }

    test.sessions.close(started.tab_id);
    assert!(!test.sessions.has_project(&opened));
}
