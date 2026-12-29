use ccterminal_lib::record::{find, folder, Record};
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

const ID: &str = "11111111-1111-4111-8111-111111111111";

/// 中の一覧の閲覧を、すべての利用者に禁止する。破棄のときに戻す。
struct Denied<'a>(&'a Path);

fn icacls(folder: &Path, args: &[&str]) {
    let output = Command::new("icacls")
        .arg(folder)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

impl<'a> Denied<'a> {
    fn new(folder: &'a Path) -> Self {
        icacls(folder, &["/deny", "*S-1-1-0:(RD)"]);
        Self(folder)
    }
}

impl Drop for Denied<'_> {
    fn drop(&mut self) {
        icacls(self.0, &["/remove:d", "*S-1-1-0"]);
    }
}

#[test]
fn record_folder_follows_config() {
    let home = Path::new(r"C:\Users\利用者");
    let default = home.join(r".claude\projects");
    assert_eq!(folder(None, home), default);
    // 空の値は、設定なしと同じ
    assert_eq!(folder(Some("".into()), home), default);
    assert_eq!(
        folder(Some(r"D:\設定 1".into()), home),
        Path::new(r"D:\設定 1\projects")
    );
}

#[test]
fn record_three_results() {
    let root = TempDir::new().unwrap();
    let projects = root.path().join("projects");
    // 置き場所がない
    assert_eq!(find(&projects, ID), Record::Unknown);

    let first = projects.join("C--work-a");
    let second = projects.join("C--work------");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    fs::write(projects.join(format!("{ID}.jsonl")), "").unwrap();
    // 同じ名前のフォルダは、記録ではない
    fs::create_dir(first.join(format!("{ID}.jsonl"))).unwrap();
    assert_eq!(find(&projects, ID), Record::Missing);

    {
        let _denied = Denied::new(&first);
        assert_eq!(find(&projects, ID), Record::Unknown);
        // 開けないフォルダがあっても、ほかで見つかれば「あり」
        fs::write(second.join(format!("{ID}.jsonl")), "").unwrap();
        assert_eq!(find(&projects, ID), Record::Found);
    }
    assert_eq!(find(&projects, ID), Record::Found);

    let _denied = Denied::new(&projects);
    assert_eq!(find(&projects, ID), Record::Unknown);
}
