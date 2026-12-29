//! 会話の記録の有無の確認と、フォルダの履歴の一覧。
//!
//! 中身は、一覧の表示に必要な項目だけを読む。ファイルへの保存と外部への送信はしない。

use crate::model;
use serde::Deserialize;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;
use uuid::Uuid;

/// 1件あたりの、先頭と末尾のそれぞれから読む量（詳細設計書 4.7）。
const PART: u64 = 64 * 1024;
/// 最後の指示の冒頭の長さ（詳細設計書 4.7）。
const PROMPT: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Record {
    Found,
    Missing,
    /// 記録の置き場所がない、または読めない。
    Unknown,
}

/// 会話の記録の置き場所。`config` は、Claude Code の環境変数 `CLAUDE_CONFIG_DIR` の値。
pub fn folder(config: Option<OsString>, home: &Path) -> PathBuf {
    config
        .filter(|value| !value.is_empty())
        .map_or_else(|| home.join(".claude"), PathBuf::from)
        .join("projects")
}

/// `projects` の下の各フォルダから、「会話の番号.jsonl」を探す。
///
/// フォルダ名の変換の決まりには依存しない。
pub fn find(projects: &Path, id: &str) -> Record {
    let name = format!("{id}.jsonl");
    let search = || -> io::Result<(bool, bool)> {
        let mut unreadable = false;
        for folder in fs::read_dir(projects)? {
            let folder = folder?;
            if folder.path().join(&name).is_file() {
                return Ok((true, unreadable));
            }
            // 開けないフォルダの中にある可能性が残る
            unreadable |= folder.path().is_dir() && fs::read_dir(folder.path()).is_err();
        }
        Ok((false, unreadable))
    };
    match search() {
        Ok((true, _)) => Record::Found,
        Ok((false, false)) => Record::Missing,
        Ok((false, true)) | Err(_) => Record::Unknown,
    }
}

/// 履歴の1件。
#[derive(Clone, Debug, PartialEq)]
pub struct Conversation {
    pub id: String,
    /// 利用者が付けた名前か、自動で付いた名前。
    pub name: Option<String>,
    /// 最後の指示の冒頭。
    pub last_prompt: Option<String>,
    pub last_used: OffsetDateTime,
}

/// 記録の1行のうち、使う項目。形式は内部用で、版によって変わるため、読めない行は無視する。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    cwd: Option<String>,
    relocated_cwd: Option<String>,
    entrypoint: Option<String>,
    custom_title: Option<String>,
    ai_title: Option<String>,
    last_prompt: Option<String>,
    timestamp: Option<String>,
}

/// `folder` で行った会話を、最後に使った日時の新しい順に返す。読めないファイルとフォルダは飛ばす。
pub fn history(projects: &Path, folder: &Path) -> Vec<Conversation> {
    let place = place_name(folder);
    let mut found = Vec::new();
    for group in fs::read_dir(projects).into_iter().flatten().flatten() {
        // 形式が変わって中身からフォルダがわからないときだけ、置き場所の名前で判断する
        let same_place = group
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(&place);
        let files = fs::read_dir(group.path()).into_iter().flatten().flatten();
        found.extend(files.filter_map(|file| conversation(&file.path(), folder, same_place)));
    }
    found.sort_by_key(|item| std::cmp::Reverse(item.last_used));
    found
}

fn conversation(path: &Path, folder: &Path, same_place: bool) -> Option<Conversation> {
    if path.extension()? != "jsonl" {
        return None;
    }
    let id = path.file_stem()?.to_str()?;
    Uuid::try_parse(id).ok()?;
    let about = fs::metadata(path).ok().filter(|about| about.is_file())?;
    let rows = rows(path).unwrap_or_default();

    // 途中で別のフォルダに移ることがあるため、移動の記録がなければ最初の作業フォルダを使う
    let moved = rows.iter().rev().find_map(|row| row.relocated_cwd.as_ref());
    let place = moved.or_else(|| rows.iter().find_map(|row| row.cwd.as_ref()));
    if !place.map_or(same_place, |place| {
        model::same_folder(Path::new(place), folder)
    }) {
        return None;
    }
    // プログラムから実行された会話
    let entrypoint = rows.iter().find_map(|row| row.entrypoint.as_ref());
    if entrypoint.is_some_and(|value| value.starts_with("sdk")) {
        return None;
    }

    let last = |pick: fn(&Row) -> Option<&String>| {
        let value = rows.iter().rev().find_map(pick)?;
        let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
        (!value.is_empty()).then_some(value)
    };
    let date = |row: &Row| OffsetDateTime::parse(row.timestamp.as_ref()?, &Rfc3339).ok();
    Some(Conversation {
        id: id.to_owned(),
        name: last(|row| row.custom_title.as_ref()).or_else(|| last(|row| row.ai_title.as_ref())),
        last_prompt: last(|row| row.last_prompt.as_ref())
            .map(|value| value.chars().take(PROMPT).collect()),
        // ファイルの更新日時は、使わなくても新しくなることがある
        last_used: match rows.iter().rev().find_map(date) {
            Some(date) => date,
            None => about.modified().ok()?.into(),
        },
    })
}

/// 先頭と末尾の行。途中で切れた行は、読めない行として除かれる。
fn rows(path: &Path) -> io::Result<Vec<Row>> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut bytes = Vec::new();
    if size <= PART * 2 {
        file.read_to_end(&mut bytes)?;
    } else {
        file.by_ref().take(PART).read_to_end(&mut bytes)?;
        bytes.push(b'\n');
        file.seek(SeekFrom::Start(size - PART))?;
        file.take(PART).read_to_end(&mut bytes)?;
    }
    let lines = bytes.split(|byte| *byte == b'\n');
    Ok(lines
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect())
}

/// 記録の置き場所の名前。英数字以外は「-」になる。
fn place_name(folder: &Path) -> String {
    let text = folder.to_string_lossy();
    text.encode_utf16()
        .map(|unit| match u8::try_from(unit) {
            Ok(byte) if byte.is_ascii_alphanumeric() => char::from(byte),
            _ => '-',
        })
        .collect()
}
