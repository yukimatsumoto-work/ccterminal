use ccterminal_lib::record::Record::{self, Found, Missing, Unknown};
use ccterminal_lib::resume::Decision::{Ask, Fork, Gone, New, Resume};
use ccterminal_lib::resume::Source::{Closed, Ended, History, Restore};
use ccterminal_lib::resume::{decide, fork_name, Decision, Situation};

#[test]
fn decision_table() {
    const PLAIN: Decision = Resume { retry_new: false };
    const RETRY: Decision = Resume { retry_new: true };
    const NOTICE: Decision = New { notice: true };
    const SILENT: Decision = New { notice: false };
    // 記録、会話の有無、復元、一覧からの再開、開き直し
    let table: [(Record, bool, [Decision; 3]); 6] = [
        (Found, true, [PLAIN; 3]),
        (Found, false, [PLAIN; 3]),
        (Missing, true, [NOTICE, Gone, NOTICE]),
        // 会話のないセッションは一覧に入らない。入っていたときも、再開できない案内にする
        (Missing, false, [SILENT, Gone, SILENT]),
        (Unknown, true, [PLAIN; 3]),
        (Unknown, false, [RETRY, PLAIN, RETRY]),
    ];
    for (record, has_conversation, expected) in table {
        for (source, expected) in [Restore, Closed, Ended].into_iter().zip(expected) {
            for allow_fork in [false, true] {
                let mut situation = Situation {
                    open_elsewhere: false,
                    record,
                    has_conversation,
                };
                let name = format!("{source:?} {situation:?} {allow_fork}");
                assert_eq!(decide(source, situation, allow_fork), expected, "{name}");

                // ほかのターミナルで開いているときは、記録に関係なく分岐
                situation.open_elsewhere = true;
                let fork = if allow_fork || source == Restore {
                    Fork
                } else {
                    Ask
                };
                assert_eq!(decide(source, situation, allow_fork), fork, "{name}");
            }
        }
    }
}

/// 履歴からの再開は、閉じたセッションの一覧からの再開と同じ決め方。
#[test]
fn history_decides_like_closed() {
    for record in [Found, Missing, Unknown] {
        for bits in 0..8 {
            let situation = Situation {
                open_elsewhere: bits & 1 > 0,
                record,
                has_conversation: bits & 2 > 0,
            };
            let decided = |source| decide(source, situation, bits & 4 > 0);
            assert_eq!(decided(History), decided(Closed), "{situation:?}");
        }
    }
}

#[test]
fn fork_name_is_suffixed() {
    assert_eq!(fork_name("画面修正"), "画面修正（分岐）");
}
