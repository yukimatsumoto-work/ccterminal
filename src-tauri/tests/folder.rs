use ccterminal_lib::folder::{check, list, open, resolve, FolderError, OpenError};
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

fn run(program: &str, args: &[&str]) {
    let output = Command::new(program).args(args).output().unwrap();
    assert!(output.status.success(), "{program} {args:?}: {output:?}");
}

fn names(project: &Path, relative: &str, show_hidden: bool) -> Vec<String> {
    let entries = list(project, relative, show_hidden).unwrap();
    entries.into_iter().map(|entry| entry.name).collect()
}

#[test]
fn not_found() {
    let root = TempDir::new().unwrap();
    let file = root.path().join("メモ.txt");
    fs::write(&file, "").unwrap();
    assert_eq!(check(root.path()), Ok(()));
    for path in [
        root.path().join("ない"),
        file,
        root.path().join("使えない?名前"),
        ".".into(),
        "".into(),
    ] {
        assert_eq!(check(&path), Err(FolderError::NotFound), "{path:?}");
    }
    let missing = list(root.path(), "ない", false);
    assert_eq!(missing, Err(FolderError::NotFound));
    let file = list(root.path(), "メモ.txt", false);
    assert_eq!(file, Err(FolderError::NotFound));
}

#[test]
fn denied() {
    let root = TempDir::new().unwrap();
    let folder = root.path().join("閲覧不可");
    fs::create_dir(&folder).unwrap();
    let path = folder.to_str().unwrap();
    run("icacls", &[path, "/deny", "*S-1-1-0:(RD)"]);
    let results = (check(&folder), list(root.path(), "閲覧不可", false));
    run("icacls", &[path, "/remove:d", "*S-1-1-0"]);
    assert_eq!(results.0, Err(FolderError::Denied));
    assert_eq!(results.1, Err(FolderError::Denied));
}

#[test]
fn outside_project() {
    let root = TempDir::new().unwrap();
    let project = root.path().join("project");
    let other = root.path().join("project2");
    fs::create_dir_all(project.join("src/部品")).unwrap();
    fs::create_dir(&other).unwrap();
    run(
        "cmd",
        &[
            "/c",
            "mklink",
            "/J",
            project.join("外").to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    let other = other.to_str().unwrap();
    for relative in [
        "..",
        "../project2",
        "src/../..",
        "src/..",
        "/",
        r"\",
        "C:",
        other,
        "外",
    ] {
        let result = resolve(&project, relative);
        assert_eq!(result, Err(FolderError::Outside), "{relative}");
        assert_eq!(list(&project, relative, true), Err(FolderError::Outside));
    }
    assert_eq!(resolve(&project, ""), Ok(project.join("")));
    let inner = project.join("src/部品");
    assert_eq!(resolve(&project, "src/部品"), Ok(inner));
}

#[test]
fn sort_order() {
    let root = TempDir::new().unwrap();
    for folder in ["src", "Docs", "資料"] {
        fs::create_dir(root.path().join(folder)).unwrap();
    }
    for file in ["b.txt", "A.txt", "README.md", "あ.txt"] {
        fs::write(root.path().join(file), "").unwrap();
    }
    fs::write(root.path().join("src/main.rs"), "").unwrap();
    assert_eq!(
        names(root.path(), "", false),
        [
            "Docs",
            "src",
            "資料",
            "A.txt",
            "b.txt",
            "README.md",
            "あ.txt"
        ]
    );
    // 1階層だけ
    assert_eq!(names(root.path(), "src", false), ["main.rs"]);
}

#[test]
fn hidden_rules() {
    let root = TempDir::new().unwrap();
    for name in [".env", "属性.txt", "普通.txt"] {
        fs::write(root.path().join(name), "").unwrap();
    }
    fs::create_dir(root.path().join(".git")).unwrap();
    let hidden = root.path().join("属性.txt");
    run("attrib", &["+h", hidden.to_str().unwrap()]);

    assert_eq!(names(root.path(), "", false), ["普通.txt"]);
    let all = list(root.path(), "", true).unwrap();
    let marks: Vec<_> = all.iter().map(|e| (e.name.as_str(), e.hidden)).collect();
    assert_eq!(
        marks,
        [
            (".git", true),
            (".env", true),
            ("属性.txt", true),
            ("普通.txt", false)
        ]
    );
}

#[test]
fn programs_not_opened() {
    let root = TempDir::new().unwrap();
    let put = |name: &str| fs::write(root.path().join(name), "").unwrap();
    let blocked = [
        "a.exe",
        "a.cmd",
        "B.BAT",
        "a.ps1",
        "a.js",
        "a.vbs",
        "a.lnk",
        "a.url",
        "a.msi",
        "a.reg",
        // Windows の判定に含まれない種類
        "a.py",
        "A.Jar",
        "a.sh",
        "a.msix",
        "a.appinstaller", // 名前が種類だけのもの
        ".bat",
    ];
    let opened = [
        "a.txt",
        "a.md",
        "a.pdf",
        "a.png",
        "a.xlsx",
        "a.docx",
        "a.html",
        "a.ts",
        "a.json",
        "bat",
        "exe.txt",
        ".gitignore",
        "LICENSE",
    ];
    for name in blocked.iter().chain(&opened) {
        put(name);
    }
    let result = |name: &str| open(root.path(), name, false, |_| true);
    // Windows は、末尾の点と空白を除いた名前のファイルを開く
    for name in blocked.iter().chain(&["B.BAT.", "a.exe ", "a.cmd. ."]) {
        assert_eq!(result(name), Err(OpenError::Blocked), "{name:?}");
    }
    for name in opened {
        assert_eq!(result(name), Ok(()), "{name:?}");
    }

    // 種類のない名前では、隣にある同じ名前のプログラムが動く
    put("LICENSE.cmd");
    assert_eq!(result("LICENSE"), Err(OpenError::Blocked));
    assert_eq!(result("a.txt"), Ok(()));
}
