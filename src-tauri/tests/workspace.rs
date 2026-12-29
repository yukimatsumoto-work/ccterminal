use ccterminal_lib::contract::{Error, LoadResult, SavedProject, Workspace};
use ccterminal_lib::sessions::{Event, Place, Sessions, QUERY_WAIT};
use ccterminal_lib::store::{ClosedSession, Layout, Loaded, Project, Session, Settings, Store};
use std::fs;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use tempfile::TempDir;

fn open(folder: &Path) -> (Sessions, Receiver<Event>) {
    let (sender, receiver) = mpsc::channel();
    let place = Place {
        settings: folder.into(),
        records: folder.join("projects"),
        claude: Box::new(|| None),
        query_wait: QUERY_WAIT,
    };
    let screen = Box::new(move |event| sender.send(event).unwrap());
    (Sessions::new(place, screen), receiver)
}

/// 会話の番号の例。
fn id(number: u32) -> String {
    format!("{number:08}-1111-4111-8111-111111111111")
}

fn project(name: &str, ids: &[u32]) -> Project {
    Project {
        path: format!(r"C:\work\{name}").into(),
        name: name.into(),
        sessions: ids
            .iter()
            .map(|&number| Session {
                conversation_id: id(number),
                name: format!("セッション {number}"),
                has_conversation: true,
            })
            .collect(),
        layout: Layout {
            panes: vec![id(ids[0])],
            active: id(ids[0]),
            col_ratio: 0.5,
            row_ratio: 0.5,
        },
    }
}

fn settings() -> Settings {
    Settings {
        active_project: Some(1),
        projects: vec![project("甲", &[1, 2, 3]), project("乙", &[4])],
        ..Settings::default()
    }
}

fn read(folder: &Path) -> Settings {
    match Store::new(folder).load() {
        Loaded::Ok(settings) => settings,
        other => panic!("{other:?}"),
    }
}

/// 画面が受け取った内容を、そのまま保存する形にする。
fn saved(workspace: Workspace) -> Vec<SavedProject> {
    let projects = workspace.projects.into_iter();
    projects
        .map(|project| SavedProject {
            name: project.name,
            active: project.active,
            sessions: project.sessions,
            layout: project.layout,
        })
        .collect()
}

#[test]
fn load_results() {
    let folder = TempDir::new().unwrap();
    let none = open(folder.path()).0.load();
    assert_eq!(none.result, LoadResult::None);
    assert!(none.projects.is_empty() && none.broken_file.is_none());

    Store::new(folder.path()).save(&settings()).unwrap();
    let ok = open(folder.path()).0.load();
    assert_eq!((ok.result, ok.broken_file), (LoadResult::Ok, None));
    let names: Vec<_> = ok.projects.iter().map(|p| (&*p.name, p.active)).collect();
    assert_eq!(names, [("甲", false), ("乙", true)]);
    let tabs: Vec<_> = ok
        .projects
        .iter()
        .flat_map(|project| project.sessions.iter().map(|s| s.tab_id))
        .collect();
    assert_eq!(tabs, [1, 2, 3, 4]);
    assert_eq!(ok.projects[1].layout.panes, [4]);

    fs::write(folder.path().join("settings.json"), "壊れた内容").unwrap();
    let broken = open(folder.path()).0.load();
    assert_eq!(broken.result, LoadResult::Broken);
    let name = broken.broken_file.unwrap();
    assert!(broken.projects.is_empty());
    assert!(folder.path().join(name).is_file());
}

#[test]
fn load_removes_expired_rows() {
    let folder = TempDir::new().unwrap();
    let row = |number, closed_at: &str| ClosedSession {
        conversation_id: id(number),
        name: "閉じた会話".into(),
        project_name: "甲".into(),
        project_path: r"C:\work\甲".into(),
        closed_at: closed_at.into(),
    };
    let recent = row(8, "2999-01-01T00:00:00+09:00");
    let settings = Settings {
        closed_sessions: vec![row(9, "2000-01-01T00:00:00+09:00"), recent.clone()],
        ..settings()
    };
    Store::new(folder.path()).save(&settings).unwrap();
    open(folder.path()).0.load();
    assert_eq!(read(folder.path()).closed_sessions, [recent]);
}

#[test]
fn layout_uses_tab_id() {
    let folder = TempDir::new().unwrap();
    Store::new(folder.path()).save(&settings()).unwrap();
    let (sessions, _events) = open(folder.path());
    let mut projects = saved(sessions.load());

    projects.reverse();
    let first = &mut projects[1];
    first.name = "新しい名前".into();
    first.active = true;
    first.sessions.rotate_left(1);
    first.sessions[0].name = "画面修正".into();
    // 画面が知らないセッション3は送られず、存在しない番号は無視する
    first.sessions.remove(1);
    first.layout.panes = vec![2, 99, 1];
    first.layout.active = 1;
    first.layout.col_ratio = 0.3;
    projects[0].active = false;
    sessions.save_layout(projects).unwrap();

    let after = read(folder.path());
    let names: Vec<_> = after.projects.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["乙", "新しい名前"]);
    assert_eq!(after.active_project, Some(1));
    let project = &after.projects[1];
    // パスと会話の番号は、Rust 側の値
    assert_eq!(project.path, Path::new(r"C:\work\甲"));
    let rows: Vec<_> = project
        .sessions
        .iter()
        .map(|s| {
            (
                s.conversation_id.clone(),
                s.name.as_str(),
                s.has_conversation,
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (id(2), "画面修正", true),
            (id(1), "セッション 1", true),
            (id(3), "セッション 3", true),
        ]
    );
    assert_eq!(project.layout.panes, [id(2), id(1)]);
    assert_eq!(project.layout.active, id(1));
    assert_eq!(project.layout.col_ratio, 0.3);
}

#[test]
fn save_failed_once() {
    let folder = TempDir::new().unwrap();
    let (sessions, events) = open(folder.path());
    let projects = saved(sessions.load());
    // 一時ファイルと同じ名前のフォルダがあると、書き込めない
    let obstacle = folder.path().join("settings.json.tmp");
    let failures = || {
        let list: Vec<_> = events.try_iter().collect();
        assert!(list.iter().all(|e| matches!(e, Event::SaveFailed(_))));
        list.len()
    };

    fs::create_dir(&obstacle).unwrap();
    sessions.save();
    sessions.save();
    assert_eq!(failures(), 1);
    // 画面からの保存は、命令の結果で毎回伝える
    let result = sessions.save_layout(projects);
    assert_eq!((result, failures()), (Err(Error::SaveFailed), 0));

    fs::remove_dir(&obstacle).unwrap();
    sessions.save();
    assert_eq!(failures(), 0);
    fs::create_dir(&obstacle).unwrap();
    sessions.save();
    assert_eq!(failures(), 1);
}
