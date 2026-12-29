//! 保存したセッションの再開の決め方（詳細設計書 4.5 の表）。

use crate::record::Record;

/// 再開の場面。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// 起動時の復元。
    Restore,
    /// 閉じたセッションの一覧からの再開。
    Closed,
    /// フォルダの履歴からの再開。
    History,
    /// CLI の終了後の開き直し。
    Ended,
}

impl Source {
    /// 開始画面の一覧から選んだ会話。新しいタブで開く。
    pub fn is_listed(self) -> bool {
        matches!(self, Source::Closed | Source::History)
    }
}

/// 会話の状態。
#[derive(Clone, Copy, Debug)]
pub struct Situation {
    /// ほかのターミナルで開いている。一覧を使えない版では false。
    pub open_elsewhere: bool,
    pub record: Record,
    /// 保存データの会話の有無。
    pub has_conversation: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// 分岐してよいかの確認が必要。まだ開始しない。
    Ask,
    Fork,
    /// 会話の続きから再開する。`retry_new` は、開始の直後に失敗したとき、新しい会話で1回だけ開始する。
    Resume {
        retry_new: bool,
    },
    /// 同じ名前のまま、新しい会話で開始する。`notice` は、記録が消えていたことを案内する。
    New {
        notice: bool,
    },
    /// 再開できないことを案内し、一覧から消す。
    Gone,
}

/// 上の行から順に判定する。`allow_fork` は、利用者が分岐に同意したかどうか。復元では確認しない。
pub fn decide(source: Source, situation: Situation, allow_fork: bool) -> Decision {
    let Situation {
        open_elsewhere,
        record,
        has_conversation,
    } = situation;
    if open_elsewhere {
        return if allow_fork || source == Source::Restore {
            Decision::Fork
        } else {
            Decision::Ask
        };
    }
    match (record, source) {
        (Record::Found, _) => Decision::Resume { retry_new: false },
        (Record::Missing, source) if source.is_listed() => Decision::Gone,
        (Record::Missing, _) => Decision::New {
            notice: has_conversation,
        },
        (Record::Unknown, source) => Decision::Resume {
            retry_new: !has_conversation && !source.is_listed(),
        },
    }
}

/// 分岐した会話の名前。
pub fn fork_name(name: &str) -> String {
    format!("{name}（分岐）")
}
