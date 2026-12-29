use ccterminal_lib::store::{ClosedSession, Layout, Loaded, Project, Session, Settings, Store};
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use tempfile::TempDir;

const ID: &str = "11111111-1111-4111-8111-111111111111";

fn sample() -> Settings {
    Settings {
        active_project: Some(0),
        projects: vec![Project {
            path: r"C:\work\備品貸出ツール".into(),
            name: "備品貸出ツール".into(),
            sessions: vec![Session {
                conversation_id: ID.into(),
                name: "画面修正".into(),
                has_conversation: true,
            }],
            layout: Layout {
                panes: vec![ID.into()],
                active: ID.into(),
                col_ratio: 0.5,
                row_ratio: 0.5,
            },
        }],
        closed_sessions: vec![ClosedSession {
            conversation_id: "33333333-3333-4333-8333-333333333333".into(),
            name: "残業集計".into(),
            project_name: "勤怠集計".into(),
            project_path: r"C:\work\勤怠集計".into(),
            closed_at: "2026-12-29T09:30:00+09:00".into(),
        }],
        ..Settings::default()
    }
}

fn names(folder: &TempDir) -> Vec<String> {
    let mut list: Vec<_> = fs::read_dir(folder.path())
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    list.sort();
    list
}

#[test]
fn missing_is_none() {
    let folder = TempDir::new().unwrap();
    let store = Store::new(folder.path().join("ccterminal"));
    assert_eq!(store.load(), Loaded::None);
    // 初回の保存で、フォルダも作る
    store.save(&sample()).unwrap();
    assert_eq!(store.load(), Loaded::Ok(sample()));
}

#[test]
fn atomic_replace() {
    let folder = TempDir::new().unwrap();
    let store = Store::new(folder.path());
    store.save(&sample()).unwrap();
    assert_eq!(names(&folder), ["settings.json"]);

    // 置き換えられないときは失敗し、元の内容が残る
    let path = folder.path().join("settings.json");
    let read_only = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    assert!(store.save(&Settings::default()).is_err());
    drop(read_only);
    assert_eq!(store.load(), Loaded::Ok(sample()));

    store.save(&Settings::default()).unwrap();
    assert_eq!(store.load(), Loaded::Ok(Settings::default()));
    assert_eq!(names(&folder), ["settings.json"]);
}

/// 読み取れない内容が別名で残り、次の保存の後も失われないこと。
fn assert_broken(text: &str) {
    let folder = TempDir::new().unwrap();
    let store = Store::new(folder.path());
    fs::write(folder.path().join("settings.json"), text).unwrap();
    let Loaded::Broken(Some(name)) = store.load() else {
        panic!("読み取れた: {text}");
    };
    assert!(name.starts_with("settings.broken-") && name.ends_with(".json"));
    store.save(&Settings::default()).unwrap();
    assert_eq!(names(&folder), [name.as_str(), "settings.json"]);
    assert_eq!(fs::read_to_string(folder.path().join(name)).unwrap(), text);
}

#[test]
fn broken_is_renamed() {
    assert_broken("");
    assert_broken("{ 途中で切れた");
    // 必須の項目がない
    assert_broken(r#"{"version":1,"active_project":null,"closed_sessions":[]}"#);
    // 会話の番号の書式が違う
    let text = serde_json::to_string(&sample()).unwrap();
    assert_broken(&text.replace(ID, "--dangerous"));
}

#[test]
fn broken_is_kept_when_rename_fails() {
    let folder = TempDir::new().unwrap();
    let store = Store::new(folder.path());
    let path = folder.path().join("settings.json");
    fs::write(&path, "壊れた内容").unwrap();
    let locked = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    assert_eq!(store.load(), Loaded::Broken(None));
    assert!(store.save(&sample()).is_err());
    drop(locked);

    store.save(&sample()).unwrap();
    let files = names(&folder);
    assert_eq!(files.len(), 2, "{files:?}");
    let kept = fs::read_to_string(folder.path().join(&files[0])).unwrap();
    assert_eq!(kept, "壊れた内容");
}

#[test]
fn newer_version_is_broken() {
    let newer = Settings {
        version: 2,
        ..sample()
    };
    assert_broken(&serde_json::to_string(&newer).unwrap());
}
