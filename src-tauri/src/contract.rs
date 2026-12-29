//! 画面と Rust の間の命令と知らせの項目（`contract/commands.json` と同じ内容）。

use crate::status;
use crate::store::ClosedSession;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// 値の一覧を持つ区分。画面との間では、小文字と「_」の文字列にする。
macro_rules! names {
    ($(#[$note:meta])* $name:ident { $($(#[$inner:meta])* $value:ident),+ $(,)? }) => {
        $(#[$note])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($(#[$inner])* $value),+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$value),+];
        }
    };
}

names!(
    /// 命令のエラーの種類。
    Error {
        FolderNotFound,
        FolderDenied,
        CliNotFound,
        SpawnFailed,
        RecordMissing,
        SessionEnded,
        SaveFailed,
        OutsideProject,
        OpenFailed,
        FileNotFound,
        FileBlocked,
    }
);
names!(LoadResult { Ok, None, Broken });
names!(Source {
    Restore,
    Closed,
    History,
    Ended
});
names!(OpenResult {
    Started,
    OpenElsewhere
});
names!(Mode {
    Resumed,
    Forked,
    New
});
names!(OpenNotice { RecordMissing });
names!(State {
    Running,
    Waiting,
    Done,
    Error,
    None
});
names!(Reason { Old, Late });

/// 状態と、受け取りなしのときの理由。
pub fn state(state: status::State) -> (State, Option<Reason>) {
    match state {
        status::State::Done => (State::Done, None),
        status::State::Running => (State::Running, None),
        status::State::Waiting => (State::Waiting, None),
        status::State::Error => (State::Error, None),
        status::State::None(status::Reason::Old) => (State::None, Some(Reason::Old)),
        status::State::None(status::Reason::Late) => (State::None, Some(Reason::Late)),
    }
}

/// 項目のまとまり。
macro_rules! items {
    ($($(#[$note:meta])* $name:ident { $($field:ident: $type:ty),* $(,)? })+) => {
        $($(#[$note])*
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        pub struct $name { $(pub $field: $type),* })+
    };
}

items! {
    Session { tab_id: u32, name: String }
    /// 分割の配置。`panes` と `active` は、セッションの番号。
    Layout { panes: Vec<u32>, active: u32, col_ratio: f64, row_ratio: f64 }
    Project { path: PathBuf, name: String, active: bool, sessions: Vec<Session>, layout: Layout }
    /// 画面から保存する分。フォルダのパスは、Rust 側の値を使う。
    SavedProject { name: String, active: bool, sessions: Vec<Session>, layout: Layout }
    Entry { name: String, is_folder: bool, hidden: bool }
    /// 履歴の1件。`last_prompt` は、名前がないときだけ入れる。
    HistoryItem {
        conversation_id: String,
        name: Option<String>,
        last_prompt: Option<String>,
        last_used: String,
    }

    // 命令の引数
    CheckFolder { path: PathBuf }
    StartSession { project_path: PathBuf, cols: u16, rows: u16 }
    OpenSavedSession { source: Source, target_id: Target, allow_fork: bool, cols: u16, rows: u16 }
    Tab { tab_id: u32 }
    WriteInput { tab_id: u32, data: String }
    ResizeSession { tab_id: u32, cols: u16, rows: u16 }
    SaveLayout { projects: Vec<SavedProject> }
    ListHistory { project_path: PathBuf }
    ListFolder { project_path: PathBuf, relative_path: String, show_hidden: bool }
    WatchFolders { project_path: PathBuf, folders: Vec<String> }
    OpenPath { project_path: PathBuf, relative_path: String }

    // 命令の戻り値
    Workspace { projects: Vec<Project>, result: LoadResult, broken_file: Option<String> }
    PickedFolder { path: Option<PathBuf> }
    Started { tab_id: u32, name: String, state: State, reason: Option<Reason> }
    /// `result` が `open_elsewhere` のとき、ほかの項目は空。
    Opened {
        result: OpenResult,
        mode: Option<Mode>,
        notice: Option<OpenNotice>,
        tab_id: Option<u32>,
        name: Option<String>,
        state: Option<State>,
        reason: Option<Reason>,
    }
    Closed { listed: bool }
    ClosedSessions { items: Vec<ClosedSession> }
    History { items: Vec<HistoryItem> }
    Folder { entries: Vec<Entry> }

    // 知らせ
    SessionState { tab_id: u32, state: State, alive: bool, reason: Option<Reason> }
    FolderChanged { folders: Vec<String> }
    SaveFailed { message: String }
}

/// 再開の対象。復元と開き直しはセッションの番号、一覧と履歴からの再開は会話の番号。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Target {
    Tab(u32),
    Conversation(String),
}
