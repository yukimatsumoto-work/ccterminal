//! 設定ファイル（settings.json）の読み書き。
//!
//! 会話の本文、入力した文字、認証情報は含めない。

use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use time::OffsetDateTime;
use uuid::Uuid;

/// 書式の版。
pub const VERSION: u32 = 1;

const FILE: &str = "settings.json";
const TEMPORARY: &str = "settings.json.tmp";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub version: u32,
    /// 選択中のプロジェクトの位置（0から）。
    pub active_project: Option<usize>,
    pub projects: Vec<Project>,
    pub closed_sessions: Vec<ClosedSession>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: VERSION,
            active_project: None,
            projects: Vec::new(),
            closed_sessions: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub path: PathBuf,
    pub name: String,
    pub sessions: Vec<Session>,
    pub layout: Layout,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub conversation_id: String,
    pub name: String,
    pub has_conversation: bool,
}

/// 分割の配置。`panes` は、左上、右上、左下、右下の順の会話の番号。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub panes: Vec<String>,
    pub active: String,
    pub col_ratio: f64,
    pub row_ratio: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClosedSession {
    pub conversation_id: String,
    pub name: String,
    pub project_name: String,
    pub project_path: PathBuf,
    /// 時差つきの ISO 8601 形式。
    pub closed_at: String,
}

#[derive(Debug, PartialEq)]
pub enum Loaded {
    /// 初回の起動。
    None,
    Ok(Settings),
    /// 読み取れない。別名で残せたときは、その名前。
    Broken(Option<String>),
}

pub struct Store {
    folder: PathBuf,
    /// 読み取れないファイルを、まだ別名にできていない。書き込みは同時に1件だけ。
    unread: Mutex<bool>,
}

impl Store {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
            unread: Mutex::new(false),
        }
    }

    pub fn load(&self) -> Loaded {
        let mut unread = self.unread.lock().unwrap();
        let path = self.folder.join(FILE);
        let bytes = match retry(|| fs::read(&path)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Loaded::None,
            other => other.ok(),
        };
        if let Some(settings) = bytes.as_deref().and_then(parse) {
            return Loaded::Ok(settings);
        }
        let name = self.set_aside().ok();
        *unread = name.is_none();
        Loaded::Broken(name)
    }

    /// 一時ファイルに全体を書き、置き換えで確定する。失敗したときは、元のファイルが残る。
    pub fn save(&self, settings: &Settings) -> io::Result<()> {
        let mut unread = self.unread.lock().unwrap();
        fs::create_dir_all(&self.folder)?;
        if *unread {
            // 読み取れなかった元のファイルを、上書きで失わないようにする
            self.set_aside()?;
            *unread = false;
        }
        let temporary = self.folder.join(TEMPORARY);
        let mut file = File::create(&temporary)?;
        file.write_all(&serde_json::to_vec_pretty(settings)?)?;
        file.sync_all()?;
        drop(file);
        retry(|| fs::rename(&temporary, self.folder.join(FILE)))
    }

    fn set_aside(&self) -> io::Result<String> {
        let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
        let stamp = format!(
            "{}{:02}{:02}-{:02}{:02}{:02}",
            now.year(),
            u8::from(now.month()),
            now.day(),
            now.hour(),
            now.minute(),
            now.second()
        );
        let mut name = format!("settings.broken-{stamp}.json");
        let mut number = 2;
        while self.folder.join(&name).exists() {
            name = format!("settings.broken-{stamp}-{number}.json");
            number += 1;
        }
        retry(|| fs::rename(self.folder.join(FILE), self.folder.join(&name)))?;
        Ok(name)
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }
}

/// ウイルス対策などが短い間だけファイルを使っているときのために、少し待ってやり直す。
fn retry<T>(mut run: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..4 {
        match run() {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                thread::sleep(Duration::from_millis(50));
            }
            other => return other,
        }
    }
    run()
}

fn parse(bytes: &[u8]) -> Option<Settings> {
    let settings: Settings = serde_json::from_slice(bytes).ok()?;
    let mut ids = settings
        .projects
        .iter()
        .flat_map(|project| project.sessions.iter().map(|s| &s.conversation_id))
        .chain(settings.closed_sessions.iter().map(|s| &s.conversation_id));
    // 会話の番号は起動の引数とファイル名に使うため、書式を確認する
    let valid =
        settings.version == VERSION && ids.all(|id| id.len() == 36 && Uuid::try_parse(id).is_ok());
    valid.then_some(settings)
}
