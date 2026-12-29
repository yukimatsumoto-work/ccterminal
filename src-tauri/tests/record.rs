use ccterminal_lib::record::{find, folder, history, Conversation, Record};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime};
use tempfile::TempDir;
use time::format_description::well_known::Rfc3339;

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

const FOLDER: &str = r"C:\work\備品貸出";

/// 会話の記録の置き場所。
struct Records(TempDir);

impl Records {
    fn new() -> Self {
        Self(TempDir::new().unwrap())
    }

    fn write(&self, place: &str, id: &str, rows: &[Value]) {
        let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
        self.write_text(place, id, &text);
    }

    fn write_text(&self, place: &str, id: &str, text: &str) {
        let place = self.0.path().join(place);
        fs::create_dir_all(&place).unwrap();
        fs::write(place.join(format!("{id}.jsonl")), text).unwrap();
    }

    fn list(&self) -> Vec<Conversation> {
        history(self.0.path(), Path::new(FOLDER))
    }

    fn only(&self) -> Conversation {
        let mut list = self.list();
        assert_eq!(list.len(), 1, "{list:?}");
        list.remove(0)
    }
}

fn id(number: u32) -> String {
    format!("{number:08}-1111-4111-8111-111111111111")
}

fn used(item: &Conversation) -> String {
    item.last_used.format(&Rfc3339).unwrap()
}

fn row(cwd: &str, time: &str) -> Value {
    json!({"type": "user", "cwd": cwd, "entrypoint": "cli", "timestamp": time, "message": {"content": "本文"}})
}

#[test]
fn history_folder_and_order() {
    let records = Records::new();
    let row = |cwd: &str, hour: u32| row(cwd, &format!("2026-12-29T{hour:02}:00:00.000Z"));
    // 日本語の名前は、置き場所では区別できない。大文字と小文字、区切りの違いは同じフォルダ
    records.write("C--work-----", &id(1), &[row(FOLDER, 1)]);
    records.write("C--work-----", &id(2), &[row(r"C:\work\勤怠集計", 2)]);
    records.write("C--work-----", &id(3), &[row("c:/WORK/備品貸出/", 3)]);
    // 途中で作業フォルダを変えても、最初のフォルダの会話
    records.write(
        "C--work-----",
        &id(4),
        &[row(FOLDER, 1), row(r"C:\work", 5)],
    );
    records.write("C--work", &id(5), &[row(r"C:\work", 6), row(FOLDER, 7)]);
    // 移動した会話は、移動先のフォルダの会話
    let moved = |to: &str| json!({"type": "relocated", "relocatedCwd": to});
    records.write("x", &id(6), &[row(r"C:\work", 4), moved(FOLDER)]);
    records.write("x", &id(7), &[row(FOLDER, 8), moved(r"C:\work")]);

    let list = records.list();
    let ids: Vec<_> = list.iter().map(|item| item.id.clone()).collect();
    assert_eq!(ids, [4, 6, 3, 1].map(id));
    assert_eq!(used(&list[0]), "2026-12-29T05:00:00Z");

    // 置き場所がない
    let none = history(&records.0.path().join("ない"), Path::new(FOLDER));
    assert!(none.is_empty());
}

#[test]
fn history_names() {
    let first = row(FOLDER, "2026-12-29T01:00:00Z");
    let custom = |text: &str| json!({"type": "custom-title", "customTitle": text});
    let auto = |text: &str| json!({"type": "ai-title", "aiTitle": text});
    let prompt = |text: &str| json!({"type": "last-prompt", "lastPrompt": text});
    let long = "あ".repeat(150);
    let cases = [
        (vec![], None, None),
        (
            vec![prompt("前"), prompt(" 1行目\n  2行目 ")],
            None,
            Some("1行目 2行目"),
        ),
        (vec![prompt(&long)], None, Some(&long[..300])),
        (
            vec![auto("前"), auto("自動"), prompt("指示")],
            Some("自動"),
            Some("指示"),
        ),
        (vec![custom("利用者"), auto("自動")], Some("利用者"), None),
        // 名前を消した会話は、自動の名前に戻る
        (
            vec![custom("利用者"), custom(""), auto("自動")],
            Some("自動"),
            None,
        ),
    ];
    for (rows, name, last_prompt) in cases {
        let records = Records::new();
        let rows: Vec<_> = [first.clone()].into_iter().chain(rows).collect();
        records.write("x", ID, &rows);
        let item = records.only();
        assert_eq!(
            (item.name.as_deref(), item.last_prompt.as_deref()),
            (name, last_prompt)
        );
    }
}

#[test]
fn history_reads_both_ends() {
    let title = json!({"type": "custom-title", "customTitle": "名前"}).to_string();
    let first = row(FOLDER, "2026-12-29T01:00:00Z").to_string();
    let last = row(FOLDER, "2026-12-29T02:00:00Z").to_string();
    let filler = |size: usize| json!({"type": "x", "text": "a".repeat(size)}).to_string();
    // 先頭と末尾の範囲が重なる大きさと、間を読み飛ばす大きさ
    for size in [0, 60_000, 65_536, 100_000, 131_072, 300_000] {
        let records = Records::new();
        records.write_text("x", ID, &[&*first, &filler(size), &title, &last].join("\n"));
        let item = records.only();
        assert_eq!(item.name.as_deref(), Some("名前"), "{size}");
        assert_eq!(used(&item), "2026-12-29T02:00:00Z", "{size}");
    }
    // 最後の行が読む範囲より長いときは、先頭でわかる分だけを使う
    let records = Records::new();
    records.write_text("x", ID, &[&*first, &title, &filler(300_000)].join("\n"));
    let item = records.only();
    assert_eq!(item.name.as_deref(), Some("名前"));
    assert_eq!(used(&item), "2026-12-29T01:00:00Z");
}

#[test]
fn history_unknown_format() {
    let records = Records::new();
    // フォルダがわからない記録は、置き場所の名前が合うときだけ、日時だけを返す
    records.write_text("c--work-----", ID, "{\"new\":1}\n壊れた行\n");
    records.write_text("C--work-xxxx", &id(1), "{\"new\":1}\n");
    let path = records.0.path().join(format!("c--work-----/{ID}.jsonl"));
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(time).unwrap();
    let item = records.only();
    assert_eq!(
        (item.id.as_str(), item.name, item.last_prompt),
        (ID, None, None)
    );
    assert_eq!(item.last_used, time);
}

#[test]
fn history_excludes() {
    let records = Records::new();
    let mut row = row(FOLDER, "2026-12-29T01:00:00Z");
    for (number, entrypoint) in ["cli", "claude-desktop", "sdk-cli", "sdk-ts", "sdk-py"]
        .into_iter()
        .enumerate()
    {
        row["entrypoint"] = json!(entrypoint);
        records.write("x", &id(number as u32), &[row.clone()]);
    }
    // 会話の番号でない名前のファイル
    records.write("x", "--help", &[row.clone()]);
    let mut ids: Vec<_> = records.list().into_iter().map(|item| item.id).collect();
    ids.sort();
    assert_eq!(ids, [0, 1].map(id));
}
