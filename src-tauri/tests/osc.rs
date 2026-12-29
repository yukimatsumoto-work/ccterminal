//! 状態の知らせ（OSC 7501）の取り出しの確認。

use ccterminal_lib::osc::{Notice, Parser, Reported};

const LIMIT: usize = 200;

fn feed(bytes: &[u8]) -> Vec<Notice> {
    Parser::new(LIMIT).feed(bytes)
}

fn state(reported: Reported) -> Notice {
    Notice::State(reported)
}

#[test]
fn both_terminators() {
    assert_eq!(feed(b"\x1b]7501;?\x07"), [Notice::Query]);
    assert_eq!(feed(b"\x1b]7501;?\x1b\\"), [Notice::Query]);
    for (text, reported) in [
        ("idle", Reported::Idle),
        ("working", Reported::Working),
        ("blocked", Reported::Blocked),
        ("done", Reported::Done),
        ("error", Reported::Error),
    ] {
        for end in ["\x07", "\x1b\\"] {
            let bytes = format!("前の文字\x1b]7501;state={text}:app=claude-code{end}後の文字");
            assert_eq!(feed(bytes.as_bytes()), [state(reported)], "{text}");
        }
    }
}

#[test]
fn split_across_reads() {
    let bytes = "あ\x1b]0;題名\x07\x1b]7501;?\x07い\x1b]7501;state=blocked:app=claude-code:kind=permission:msg=許可\x1b\\う\x1b]7501;state=done:app=claude-code\x07";
    let expected = [
        Notice::Query,
        state(Reported::Blocked),
        state(Reported::Done),
    ];
    // すべての位置での2分割と、1バイトずつの読み取り
    for at in 0..=bytes.len() {
        let (head, tail) = bytes.as_bytes().split_at(at);
        let mut parser = Parser::new(LIMIT);
        let mut notices = parser.feed(head);
        notices.extend(parser.feed(tail));
        assert_eq!(notices, expected, "分割の位置: {at}");
    }
    let mut parser = Parser::new(LIMIT);
    let notices: Vec<_> = bytes.bytes().flat_map(|b| parser.feed(&[b])).collect();
    assert_eq!(notices, expected);
}

#[test]
fn invalid_is_ignored() {
    for bytes in [
        "\x1b]7501;state=clear\x07",
        "\x1b]7501;state=unknown:app=claude-code\x07",
        "\x1b]7501;app=claude-code\x07",
        "\x1b]7501;\x07",
        "\x1b]7501\x07",
        "\x1b]75010;state=done\x07",
        "\x1b]0;7501;state=done\x07",
        "\x1b]7501;state=done\x18",
        "7501;state=done\x07",
    ] {
        assert_eq!(feed(bytes.as_bytes()), [], "{bytes:?}");
        // 読み捨てた後の知らせは受け取る
        let next = format!("{bytes}\x1b]7501;state=working:app=claude-code\x07");
        assert_eq!(
            feed(next.as_bytes()),
            [state(Reported::Working)],
            "{bytes:?}"
        );
    }
    // 文章の中の「state=」は使わない
    assert_eq!(
        feed(b"\x1b]7501;state=error:app=claude-code:msg=x:state=done\x07"),
        [state(Reported::Error)]
    );
    // 終わりの記号のない知らせの途中で、次の知らせが始まったとき
    assert_eq!(
        feed(b"\x1b]7501;state=error\x1b]7501;state=done\x07"),
        [state(Reported::Done)]
    );
}

#[test]
fn over_limit_is_dropped() {
    let head = "7501;state=done:msg=";
    let notice = |length: usize| format!("\x1b]{head}{}\x07", "x".repeat(length - head.len()));
    assert_eq!(feed(notice(LIMIT).as_bytes()), [state(Reported::Done)]);
    assert_eq!(feed(notice(LIMIT + 1).as_bytes()), []);

    let next = format!("{}\x1b]7501;state=idle\x07", notice(LIMIT * 100));
    assert_eq!(feed(next.as_bytes()), [state(Reported::Idle)]);
}
