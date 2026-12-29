use ccterminal_lib::osc::{Notice, Reported};
use ccterminal_lib::status::{Outcome, Reason, State, Status};
use Reported::{Blocked, Error, Idle, Working};

fn send(status: &mut Status, reported: Reported) -> Outcome {
    status.on_notice(Notice::State(reported))
}

/// それぞれの状態にしたセッション。最後の2つは、CLI の終了後と受け取りなし。
fn all() -> Vec<(&'static str, Status)> {
    let reach = |list: &[Reported]| {
        let mut status = Status::start(true);
        for &reported in list {
            send(&mut status, reported);
        }
        status
    };
    let mut ended = Status::start(true);
    ended.on_exit(0);
    vec![
        ("完了", reach(&[Idle])),
        ("実行中", reach(&[Working])),
        ("入力待ち", reach(&[Working, Blocked])),
        ("エラー", reach(&[Working, Error])),
        ("終了", ended),
        ("受け取りなし", Status::start(false)),
    ]
}

#[test]
fn transition_table() {
    for (name, _) in all() {
        let make = || all().into_iter().find(|(n, _)| *n == name).unwrap().1;
        let before = (make().state(), make().alive());
        let expected = [
            (Working, State::Running),
            (Blocked, State::Waiting),
            (Idle, State::Done),
            (Reported::Done, State::Done),
            (Error, State::Error),
        ];
        for (reported, next) in expected {
            let mut status = make();
            let outcome = send(&mut status, reported);
            // CLI の終了後は、知らせで変わらない
            let after = if name == "終了" {
                before
            } else {
                (next, true)
            };
            assert_eq!(
                (status.state(), status.alive()),
                after,
                "{name} {reported:?}"
            );
            assert_eq!(outcome.changed, after != before, "{name} {reported:?}");
        }
        let mut status = make();
        status.on_exit(0);
        assert_eq!((status.state(), status.alive()), (State::Error, false));
    }
}

#[test]
fn notify_table() {
    // 直前の状態ごとの、blocked、done、idle、error、異常終了、正常終了での通知の有無
    let table = [
        ("完了", [true, false, false, true, true, false]),
        ("実行中", [true, true, false, true, true, false]),
        ("入力待ち", [false, true, false, true, true, false]),
        ("エラー", [true, false, false, false, false, false]),
        ("終了", [false; 6]),
        ("受け取りなし", [true, false, false, true, false, false]),
    ];
    for (name, expected) in table {
        for closing in [false, true] {
            let make = || {
                let mut status = all().into_iter().find(|(n, _)| *n == name).unwrap().1;
                if closing {
                    status.on_closing();
                }
                status
            };
            let actual = [
                send(&mut make(), Blocked).notify,
                send(&mut make(), Reported::Done).notify,
                send(&mut make(), Idle).notify,
                send(&mut make(), Error).notify,
                make().on_exit(1).notify,
                make().on_exit(0).notify,
            ];
            let expected = if closing { [false; 6] } else { expected };
            assert_eq!(actual, expected, "{name} 閉じる途中={closing}");
        }
    }
}

#[test]
fn late_after_10s() {
    let mut silent = Status::start(true);
    assert_eq!(
        silent.on_timeout(),
        Outcome {
            changed: true,
            notify: false
        }
    );
    assert_eq!(silent.state(), State::None(Reason::Late));

    let mut asked = Status::start(true);
    asked.on_notice(Notice::Query);
    assert!(!asked.on_timeout().changed);
    assert_eq!(asked.state(), State::Done);

    let mut old = Status::start(false);
    assert!(!old.on_timeout().changed);
    assert_eq!(old.state(), State::None(Reason::Old));

    let mut ended = Status::start(true);
    ended.on_exit(1);
    assert!(!ended.on_timeout().changed);
}

#[test]
fn late_then_recovers() {
    let mut status = Status::start(true);
    status.on_timeout();
    // 問い合わせだけでは変わらず、次の状態の知らせで変わる
    assert!(!status.on_notice(Notice::Query).changed);
    assert_eq!(status.state(), State::None(Reason::Late));
    assert!(send(&mut status, Working).changed);
    assert_eq!(status.state(), State::Running);
}
