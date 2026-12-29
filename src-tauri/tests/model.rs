use ccterminal_lib::model::{
    expire, next_session_name, project_name, repair, replace_id, same_folder, timestamp,
};
use ccterminal_lib::store::{ClosedSession, Layout, Project, Session, Settings};
use std::path::Path;
use time::{Duration, OffsetDateTime, UtcOffset};

fn project(path: &str, ids: &[&str], panes: &[&str], active: &str) -> Project {
    Project {
        path: path.into(),
        name: path.into(),
        sessions: ids
            .iter()
            .map(|id| Session {
                conversation_id: (*id).into(),
                name: (*id).into(),
                has_conversation: false,
            })
            .collect(),
        layout: Layout {
            panes: panes.iter().map(|id| (*id).into()).collect(),
            active: active.into(),
            col_ratio: 0.3,
            row_ratio: 0.7,
        },
    }
}

fn ids(project: &Project) -> Vec<&str> {
    let sessions = project.sessions.iter();
    sessions.map(|s| s.conversation_id.as_str()).collect()
}

#[test]
fn next_session_name_uses_largest_number() {
    assert_eq!(next_session_name([]), "セッション 1");
    let names = ["セッション 2", "画面修正", "セッション 10", "セッション x"];
    assert_eq!(next_session_name(names), "セッション 11");
}

#[test]
fn project_name_is_folder_name() {
    assert_eq!(project_name(Path::new(r"C:\work\備品 貸出")), "備品 貸出");
    assert_eq!(project_name(Path::new(r"D:\")), r"D:\");
}

#[test]
fn same_folder_ignores_case() {
    let same = |a: &str, b: &str| same_folder(Path::new(a), Path::new(b));
    assert!(same(r"C:\Work\Tool", r"c:\work\tool\"));
    assert!(same(r"C:\work\tool", "C:/work/tool"));
    assert!(!same(r"C:\work\tool", r"C:\work\tool2"));
}

#[test]
fn replace_id_updates_layout() {
    let mut target = project("p", &["a", "b", "c"], &["a", "b"], "b");
    assert!(replace_id(&mut target, "b", "new"));
    assert_eq!(ids(&target), ["a", "new", "c"]);
    assert_eq!(target.layout.panes, ["a", "new"]);
    assert_eq!(target.layout.active, "new");

    let before = target.clone();
    assert!(!replace_id(&mut target, "ない番号", "x"));
    assert_eq!(target, before);
}

#[test]
fn dangling_pane_removed() {
    let mut settings = Settings {
        active_project: Some(1),
        projects: vec![
            project("空", &[], &[], ""),
            project("一部", &["a", "b"], &["消えた", "b", "b"], "消えた"),
            project("全部", &["c", "d"], &["消えた"], "消えた"),
            project(
                "多すぎ",
                &["1", "2", "3", "4", "5"],
                &["1", "2", "3", "4", "5"],
                "5",
            ),
        ],
        ..Settings::default()
    };
    settings.projects[2].layout.col_ratio = 0.95;
    settings.projects[2].layout.row_ratio = f64::NAN;
    repair(&mut settings);

    let result: Vec<_> = settings
        .projects
        .iter()
        .map(|p| {
            (
                p.name.as_str(),
                p.layout.panes.join(","),
                p.layout.active.as_str(),
            )
        })
        .collect();
    assert_eq!(
        result,
        [
            ("一部", "b".to_owned(), "b"),
            ("全部", "c".to_owned(), "c"),
            ("多すぎ", "1,2,3,4".to_owned(), "1"),
        ]
    );
    // 空のプロジェクトが消えても、選択中のプロジェクトは同じ
    assert_eq!(settings.active_project, Some(0));
    let ratios = |at: usize| {
        let layout = &settings.projects[at].layout;
        (layout.col_ratio, layout.row_ratio)
    };
    assert_eq!(ratios(0), (0.3, 0.7));
    assert_eq!(ratios(1), (0.8, 0.5));
}

#[test]
fn selection_is_repaired() {
    let mut settings = Settings {
        active_project: Some(9),
        projects: vec![project("p", &["a"], &["a"], "a")],
        ..Settings::default()
    };
    repair(&mut settings);
    assert_eq!(settings.active_project, Some(0));
    settings.projects.clear();
    repair(&mut settings);
    assert_eq!(settings.active_project, None);
}

#[test]
fn expiry_boundary() {
    let japan = UtcOffset::from_hms(9, 0, 0).unwrap();
    let now = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
    let row = |name: &str, closed_at: String| ClosedSession {
        conversation_id: name.into(),
        name: name.into(),
        project_name: "p".into(),
        project_path: "p".into(),
        closed_at,
    };
    let ago = |time: Duration| timestamp((now - time).to_offset(japan));
    let mut rows = vec![
        row("読めない", "昨日".into()),
        row("30日", ago(Duration::days(30))),
        row("30日と1秒", ago(Duration::days(30) + Duration::seconds(1))),
        row("1時間", ago(Duration::hours(1))),
        // 時差が違っても、時刻で比べる
        row("2時間", timestamp(now - Duration::hours(2))),
    ];
    assert!(
        rows[1].closed_at.ends_with("+09:00"),
        "{}",
        rows[1].closed_at
    );
    expire(&mut rows, now);
    let names: Vec<_> = rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["1時間", "2時間", "30日", "読めない"]);
}
