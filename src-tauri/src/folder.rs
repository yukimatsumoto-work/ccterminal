//! フォルダの確認と、中の一覧。

use std::fs::{self, DirEntry};
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use windows::core::HSTRING;
use windows::Win32::UI::Shell::AssocIsDangerous;

const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;

/// Windows の判定（`AssocIsDangerous`）に含まれない、実行できる種類。
const PROGRAMS: [&str; 26] = [
    "ahk",
    "appinstaller",
    "application",
    "appx",
    "appxbundle",
    "au3",
    "bash",
    "diagcab",
    "jar",
    "jnlp",
    "lua",
    "msix",
    "msixbundle",
    "php",
    "py",
    "pyc",
    "pyw",
    "pyz",
    "pyzw",
    "rb",
    "rdp",
    "search-ms",
    "sh",
    "tcl",
    "wsb",
    "xll",
];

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
    /// 実行できる種類のファイル。
    Blocked,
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

/// 開くとプログラムが動くファイルかどうか。
fn is_program(path: &Path) -> Result<bool, FolderError> {
    // Windows は末尾の点と空白を無視して開くため、実際の名前でも判定する
    let actual = fs::canonicalize(path)?;
    let names = [path, &actual].map(|path| path.file_name().unwrap_or_default().to_string_lossy());
    if names.iter().any(|name| has_program_type(name)) {
        return Ok(true);
    }
    // 種類のない名前では、同じフォルダの「名前.exe」などが動く
    let prefix = format!("{}.", names[1].to_lowercase());
    let siblings = fs::read_dir(actual.parent().unwrap_or(&actual))?;
    Ok(siblings.flatten().any(|item| {
        let name = item.file_name().to_string_lossy().to_lowercase();
        name.strip_prefix(&prefix)
            .is_some_and(|rest| !rest.contains('.') && has_program_type(&name))
    }))
}

fn has_program_type(name: &str) -> bool {
    let Some((_, kind)) = name.rsplit_once('.') else {
        return false;
    };
    let kind = kind.to_lowercase();
    PROGRAMS.contains(&kind.as_str())
        || unsafe { AssocIsDangerous(&HSTRING::from(format!(".{kind}"))) }.as_bool()
}

/// プロジェクトの中のフォルダかファイルを、`open` で表示する。種類が違うときは「見つからない」にする。
/// 実行できる種類のファイルは開かない。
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
    if !is_folder && is_program(&path).map_err(OpenError::Folder)? {
        return Err(OpenError::Blocked);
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
