//! 会話の記録の有無の確認。有無だけを調べ、中身は読まない。

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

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
