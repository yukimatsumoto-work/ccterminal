//! 状態の変化を知らせる Windows の通知。

use tauri_winrt_notification::Toast;

/// 通知に書く3項目。
pub struct Message<'a> {
    pub project: &'a str,
    pub session: &'a str,
    pub state: &'a str,
}

impl Message<'_> {
    /// 表示する順の文面。1行目は太字の題名になる。
    pub fn lines(&self) -> [&str; 3] {
        [self.project, self.session, self.state]
    }
}

/// 通知を1回表示する。`clicked` は、通知を押したときに別のスレッドで呼ばれる。
///
/// `app_id` は、スタートメニューのショートカットなどで Windows に登録済みの識別名。
pub fn show(
    app_id: &str,
    message: &Message,
    clicked: impl Fn() + Send + 'static,
) -> Result<(), tauri_winrt_notification::Error> {
    let [title, first, second] = message.lines();
    Toast::new(app_id)
        .title(title)
        .text1(first)
        .text2(second)
        .on_activated(move |_| {
            clicked();
            Ok(())
        })
        .show()
}
