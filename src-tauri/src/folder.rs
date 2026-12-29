//! フォルダの確認と、中の一覧。

use std::fs::{self, DirEntry};
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderError {
    /// 見つからない（E-01）。
    NotFound,
    /// 閲覧できない（E-02）。
    Denied,
    /// プロジェクトのフォルダの外。
    Outside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenError {
    Folder(FolderError),
    /// 表示に使うアプリを起動できない。
    Failed,
}

impl From<io::Error> for FolderError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound
            | io::ErrorKind::NotADirectory
            | io::ErrorKind::InvalidFilename
            | io::ErrorKind::InvalidInput => Self::NotFound,
            _ => Self::Denied,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub is_folder: bool,
    pub hidden: bool,
}

/// 実在し、中の一覧を閲覧できるフォルダかどうか。
pub fn check(folder: &Path) -> Result<(), FolderError> {
    // 相対パスは、アプリの作業フォルダによって指す先が変わる
    if !folder.is_absolute() || !fs::metadata(folder)?.is_dir() {
        return Err(FolderError::NotFound);
    }
    fs::read_dir(folder)?;
    Ok(())
}

/// プロジェクトの中のパスに直す。リンクの先も含めて、外を指すものは拒否する。
pub fn resolve(project: &Path, relative: &str) -> Result<PathBuf, FolderError> {
    let relative = Path::new(relative);
    let inside = relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)));
    if !inside {
        return Err(FolderError::Outside);
    }
    let path = project.join(relative);
    if !fs::canonicalize(&path)?.starts_with(fs::canonicalize(project)?) {
        return Err(FolderError::Outside);
    }
    Ok(path)
}

/// プロジェクトの中のフォルダかファイルを、`open` で表示する。種類が違うときは「見つからない」にする。
pub fn open(
    project: &Path,
    relative: &str,
    is_folder: bool,
    open: impl FnOnce(&Path) -> bool,
) -> Result<(), OpenError> {
    let path = resolve(project, relative).map_err(OpenError::Folder)?;
    if path.is_dir() != is_folder {
        return Err(OpenError::Folder(FolderError::NotFound));
    }
    open(&path).then_some(()).ok_or(OpenError::Failed)
}

/// 1階層だけの一覧。フォルダ、ファイルの順で、それぞれ名前順。
pub fn list(project: &Path, relative: &str, show_hidden: bool) -> Result<Vec<Entry>, FolderError> {
    let folder = resolve(project, relative)?;
    let mut entries: Vec<_> = fs::read_dir(folder)?
        // 一覧の途中で消えたものなど、読めない項目は除く
        .filter_map(|item| entry(&item.ok()?))
        .filter(|entry| show_hidden || !entry.hidden)
        .collect();
    entries.sort_by_cached_key(|entry| {
        (
            !entry.is_folder,
            entry.name.to_lowercase(),
            entry.name.clone(),
        )
    });
    Ok(entries)
}

fn entry(item: &DirEntry) -> Option<Entry> {
    let name = item.file_name().to_string_lossy().into_owned();
    let attributes = item.metadata().ok()?.file_attributes();
    Some(Entry {
        is_folder: item.path().is_dir(),
        hidden: name.starts_with('.') || attributes & FILE_ATTRIBUTE_HIDDEN != 0,
        name,
    })
}
