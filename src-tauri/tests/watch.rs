use ccterminal_lib::folder::{open, FolderError, OpenError};
use ccterminal_lib::watch::{Watch, INTERVAL};
use std::fs;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;

fn start() -> (TempDir, Watch, Receiver<(Instant, Vec<String>)>) {
    let root = TempDir::new().unwrap();
    fs::create_dir_all(root.path().join("src/部品")).unwrap();
    fs::create_dir(root.path().join("docs")).unwrap();
    let (sender, receiver) = mpsc::channel();
    let watch = Watch::new(move |folders| drop(sender.send((Instant::now(), folders))));
    (root, watch, receiver)
}

fn list(folders: &[&str]) -> Vec<String> {
    folders.iter().map(|&folder| folder.to_owned()).collect()
}

fn next(reports: &Receiver<(Instant, Vec<String>)>) -> Vec<String> {
    reports.recv_timeout(Duration::from_secs(5)).unwrap().1
}

fn assert_quiet(reports: &Receiver<(Instant, Vec<String>)>) {
    let extra = reports.recv_timeout(INTERVAL * 3);
    assert!(extra.is_err(), "{extra:?}");
}

#[test]
fn change_is_reported() {
    let (root, watch, reports) = start();
    watch.set(root.path(), &list(&["", "src/部品"])).unwrap();
    let file = root.path().join("src/部品/a.txt");
    fs::write(&file, "").unwrap();
    assert_eq!(next(&reports), ["src/部品"]);
    fs::rename(&file, file.with_file_name("b.txt")).unwrap();
    assert_eq!(next(&reports), ["src/部品"]);
    fs::remove_file(file.with_file_name("b.txt")).unwrap();
    assert_eq!(next(&reports), ["src/部品"]);
    fs::create_dir(root.path().join("新しいフォルダ")).unwrap();
    assert_eq!(next(&reports), [""]);

    // 中身だけの変更と、開いていないフォルダの変化は知らせない
    fs::write(root.path().join("docs/c.txt"), "").unwrap();
    assert_quiet(&reports);
    let kept = root.path().join("d.txt");
    fs::write(&kept, "").unwrap();
    assert_eq!(next(&reports), [""]);
    fs::write(&kept, "変更").unwrap();
    assert_quiet(&reports);
}

#[test]
fn changes_are_batched() {
    let (root, watch, reports) = start();
    watch.set(root.path(), &list(&["", "src"])).unwrap();
    // 1.5秒の間、変化を続ける
    let begin = Instant::now();
    for number in 0.. {
        if begin.elapsed() > Duration::from_millis(1500) {
            break;
        }
        let folder = if number % 2 == 0 { "" } else { "src" };
        fs::write(root.path().join(folder).join(format!("{number}.txt")), "").unwrap();
        thread::sleep(Duration::from_millis(10));
    }
    thread::sleep(INTERVAL * 2);
    let all: Vec<_> = reports.try_iter().collect();
    // 静まるのを待たず、一定の間隔で、フォルダごとに1つにまとめて届く
    assert!((3..=6).contains(&all.len()), "{}回", all.len());
    assert!(all[0].0 - begin < Duration::from_secs(1));
    for pair in all.windows(2) {
        assert!(pair[1].0 - pair[0].0 >= INTERVAL.mul_f64(0.9));
    }
    assert!(all[..all.len() - 1]
        .iter()
        .all(|(_, folders)| *folders == ["", "src"]));
}

#[test]
fn watch_is_replaced() {
    let (root, watch, reports) = start();
    watch.set(root.path(), &list(&["src"])).unwrap();
    watch.set(root.path(), &list(&["docs", "ない"])).unwrap();
    fs::write(root.path().join("src/a.txt"), "").unwrap();
    assert_quiet(&reports);
    fs::write(root.path().join("docs/a.txt"), "").unwrap();
    assert_eq!(next(&reports), ["docs"]);

    // 範囲外を含む指定は拒否し、前の監視を続ける
    let result = watch.set(root.path(), &list(&["src", ".."]));
    assert_eq!(result, Err(FolderError::Outside));
    fs::write(root.path().join("docs/b.txt"), "").unwrap();
    assert_eq!(next(&reports), ["docs"]);

    watch.set(root.path(), &[]).unwrap();
    fs::write(root.path().join("docs/c.txt"), "").unwrap();
    assert_quiet(&reports);
}

#[test]
fn open_outside_refused() {
    let (root, _, _) = start();
    let project = root.path().join("src");
    fs::write(root.path().join("docs/外.txt"), "").unwrap();
    fs::write(project.join("中.txt"), "").unwrap();
    let not_found = Err(OpenError::Folder(FolderError::NotFound));
    let outside = Err(OpenError::Folder(FolderError::Outside));
    for (relative, is_folder, expected) in [
        ("..", true, outside),
        ("../docs/外.txt", false, outside),
        ("ない", true, not_found),
        // 種類の違い
        ("中.txt", true, not_found),
        ("部品", false, not_found),
    ] {
        let result = open(&project, relative, is_folder, |path| panic!("{path:?}"));
        assert_eq!(result, expected, "{relative}");
    }
    let mut opened = Vec::new();
    for (relative, is_folder) in [("", true), ("部品", true), ("中.txt", false)] {
        let result = open(&project, relative, is_folder, |path| {
            opened.push(path.to_owned());
            true
        });
        assert_eq!(result, Ok(()));
    }
    assert_eq!(
        opened,
        [
            project.join(""),
            project.join("部品"),
            project.join("中.txt")
        ]
    );
    let failed = open(&project, "中.txt", false, |_| false);
    assert_eq!(failed, Err(OpenError::Failed));
}
