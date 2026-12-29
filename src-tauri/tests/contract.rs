//! `contract/commands.json` と Rust の型の照合。

use ccterminal_lib::contract::*;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

fn contract() -> Value {
    serde_json::from_str(include_str!("../../contract/commands.json")).unwrap()
}

/// 型の書き方に合う値の例。省略できる項目は空も含める。
fn samples(contract: &Value, kind: &str) -> Vec<Value> {
    if let Some(kind) = kind.strip_suffix('?') {
        let mut list = samples(contract, kind);
        list.push(Value::Null);
        return list;
    }
    if let Some(kind) = kind.strip_suffix("[]") {
        return vec![json!([]), Value::from(samples(contract, kind))];
    }
    match kind {
        "string" => vec![json!("文字")],
        "integer" => vec![json!(3)],
        "number" => vec![json!(0.25)],
        "boolean" => vec![json!(true), json!(false)],
        "integer/string" => vec![json!(3), json!("文字")],
        _ => match contract["types"].get(kind) {
            Some(fields) => objects(contract, fields),
            None => kind.split('|').map(Value::from).collect(),
        },
    }
}

/// すべての項目を含む例。項目ごとの値の例が、どれも1回以上現れる。
fn objects(contract: &Value, fields: &Value) -> Vec<Value> {
    let columns: Vec<_> = fields
        .as_object()
        .unwrap()
        .iter()
        // 出力の送り先は、Tauri の部品が受け取る
        .filter(|(_, kind)| *kind != "channel")
        .map(|(name, kind)| (name, samples(contract, kind.as_str().unwrap())))
        .collect();
    let count = columns.iter().map(|(_, list)| list.len()).max();
    (0..count.unwrap_or(1))
        .map(|at| {
            let row = columns
                .iter()
                .map(|(name, list)| ((*name).clone(), list[at % list.len()].clone()));
            Value::from(row.collect::<Map<_, _>>())
        })
        .collect()
}

struct Checker {
    contract: Value,
    checked: BTreeSet<String>,
}

impl Checker {
    /// 例を Rust の型に変え、元に戻したときに同じになること。項目の過不足と型の違いで失敗する。
    fn check<T: Serialize + DeserializeOwned>(&mut self, place: &str) {
        let fields = self.contract.pointer(place).expect(place);
        for sample in objects(&self.contract, fields) {
            let value: T = serde_json::from_value(sample.clone())
                .unwrap_or_else(|error| panic!("{place} {sample}: {error}"));
            assert_eq!(serde_json::to_value(value).unwrap(), sample, "{place}");
        }
        self.checked.insert(place.to_owned());
    }
}

/// 項目のある場所の一覧。
fn places(contract: &Value) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    for (name, command) in contract["commands"].as_object().unwrap() {
        for part in ["request", "response"] {
            if !command[part].as_object().unwrap().is_empty() {
                all.insert(format!("/commands/{name}/{part}"));
            }
        }
    }
    for (name, fields) in contract["events"].as_object().unwrap() {
        // 出力は加工しないバイト列で、項目に分けない
        if fields != &json!({"data": "bytes"}) {
            all.insert(format!("/events/{name}"));
        }
    }
    all
}

#[test]
fn types_match_contract() {
    let mut checker = Checker {
        contract: contract(),
        checked: BTreeSet::new(),
    };
    checker.check::<Workspace>("/commands/load_workspace/response");
    checker.check::<PickedFolder>("/commands/pick_folder/response");
    checker.check::<CheckFolder>("/commands/check_folder/request");
    checker.check::<StartSession>("/commands/start_session/request");
    checker.check::<Started>("/commands/start_session/response");
    checker.check::<OpenSavedSession>("/commands/open_saved_session/request");
    checker.check::<Opened>("/commands/open_saved_session/response");
    checker.check::<Tab>("/commands/ack_output/request");
    checker.check::<WriteInput>("/commands/write_input/request");
    checker.check::<ResizeSession>("/commands/resize_session/request");
    checker.check::<Tab>("/commands/close_session/request");
    checker.check::<Closed>("/commands/close_session/response");
    checker.check::<SaveLayout>("/commands/save_layout/request");
    checker.check::<ClosedSessions>("/commands/list_closed_sessions/response");
    checker.check::<ListHistory>("/commands/list_history/request");
    checker.check::<History>("/commands/list_history/response");
    checker.check::<ListFolder>("/commands/list_folder/request");
    checker.check::<Folder>("/commands/list_folder/response");
    checker.check::<WatchFolders>("/commands/watch_folders/request");
    checker.check::<OpenPath>("/commands/open_in_explorer/request");
    checker.check::<OpenPath>("/commands/open_with_default_app/request");
    checker.check::<SessionState>("/events/session_state");
    checker.check::<FolderChanged>("/events/folder_changed");
    checker.check::<Tab>("/events/focus_session");
    checker.check::<SaveFailed>("/events/save_failed");
    assert_eq!(checker.checked, places(&checker.contract));
}

#[test]
fn names_match_contract() {
    fn names<T: Serialize>(all: &[T]) -> Vec<String> {
        all.iter()
            .map(|value| serde_json::to_value(value).unwrap())
            .map(|value| value.as_str().unwrap().to_owned())
            .collect()
    }
    let contract = contract();
    let listed: Vec<_> = contract["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect();
    assert_eq!(names(Error::ALL), listed);
    let used: BTreeSet<_> = contract["commands"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|command| command["errors"].as_array().unwrap())
        .map(|name| name.as_str().unwrap())
        .collect();
    assert_eq!(used, listed.into_iter().collect());

    let table = [
        (
            "/commands/load_workspace/response/result",
            names(LoadResult::ALL),
        ),
        (
            "/commands/open_saved_session/request/source",
            names(Source::ALL),
        ),
        (
            "/commands/open_saved_session/response/result",
            names(OpenResult::ALL),
        ),
        (
            "/commands/open_saved_session/response/mode",
            names(Mode::ALL),
        ),
        (
            "/commands/open_saved_session/response/notice",
            names(OpenNotice::ALL),
        ),
        ("/events/session_state/state", names(State::ALL)),
        ("/events/session_state/reason", names(Reason::ALL)),
    ];
    for (place, names) in table {
        let kind = contract.pointer(place).unwrap().as_str().unwrap();
        assert_eq!(kind.trim_end_matches('?'), names.join("|"), "{place}");
    }
}

#[test]
fn registered_commands_match() {
    let source = include_str!("../src/lib.rs");
    let list = source.split_once("generate_handler![").unwrap().1;
    let list = list.split_once(']').unwrap().0;
    let registered: Vec<_> = list
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| name.strip_prefix("commands::").unwrap().to_owned())
        .collect();
    assert_eq!(registered.len(), 17);
    let contract = contract();
    let listed: BTreeSet<_> = contract["commands"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(registered.into_iter().collect::<BTreeSet<_>>(), listed);
}
