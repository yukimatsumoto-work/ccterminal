//! 通知の文面の確認。表示と、押したことの受け取りは、例 `notify_click` を使って人が確認する。

use ccterminal_lib::notify::Message;

#[test]
fn toast_has_three_items() {
    let message = Message {
        project: "備品貸出ツール",
        session: "画面の修正",
        state: "入力待ち",
    };
    assert_eq!(
        message.lines(),
        ["備品貸出ツール", "画面の修正", "入力待ち"]
    );
}
