//! セッションの状態の移り変わりと、通知の条件（詳細設計書 4.6）。

use crate::osc::{Notice, Reported};

/// 状態を受け取れない理由。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// 状態の知らせに未対応の古い版。
    Old,
    /// 開始から10秒以内に問い合わせが届かない。
    Late,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// 完了。
    Done,
    /// 実行中。
    Running,
    /// 入力待ち。
    Waiting,
    /// エラー・終了。
    Error,
    /// 受け取りなし。
    None(Reason),
}

impl State {
    /// 通知に書く名前。
    pub fn label(self) -> &'static str {
        match self {
            State::Done => "完了",
            State::Running => "実行中",
            State::Waiting => "入力待ち",
            State::Error => "エラー・終了",
            State::None(_) => "受け取りなし",
        }
    }
}

/// 契機ごとの結果。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// 状態か、CLI が動作中かどうかが変わった。
    pub changed: bool,
    /// Windows の通知を表示する。
    pub notify: bool,
}

/// 1つのセッションの状態。
#[derive(Debug)]
pub struct Status {
    state: State,
    alive: bool,
    heard: bool,
    closing: bool,
}

impl Status {
    /// 開始した直後の状態。`supported` は、状態の知らせに対応する版かどうか。
    pub fn start(supported: bool) -> Self {
        Self {
            state: if supported {
                State::Done
            } else {
                State::None(Reason::Old)
            },
            alive: true,
            heard: false,
            closing: false,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// CLI が動作中かどうか。
    pub fn alive(&self) -> bool {
        self.alive
    }

    pub fn on_notice(&mut self, notice: Notice) -> Outcome {
        if !self.alive {
            return Outcome::default();
        }
        self.heard = true;
        let Notice::State(reported) = notice else {
            return Outcome::default();
        };
        let before = self.state;
        let (next, notify) = match reported {
            Reported::Working => (State::Running, false),
            Reported::Blocked => (State::Waiting, before != State::Waiting),
            Reported::Done => (
                State::Done,
                matches!(before, State::Running | State::Waiting),
            ),
            // 開始の直後と中断を示すため、通知しない
            Reported::Idle => (State::Done, false),
            Reported::Error => (State::Error, before != State::Error),
        };
        self.change(next, true, notify)
    }

    /// 開始から10秒が過ぎたとき。
    pub fn on_timeout(&mut self) -> Outcome {
        if self.heard || !self.alive || self.state == State::None(Reason::Old) {
            return Outcome::default();
        }
        self.change(State::None(Reason::Late), true, false)
    }

    /// 利用者がセッションを閉じるか、アプリを終了するとき。この後の終了は通知しない。
    pub fn on_closing(&mut self) {
        self.closing = true;
    }

    /// CLI が終了したとき。
    pub fn on_exit(&mut self, code: u32) -> Outcome {
        if !self.alive {
            return Outcome::default();
        }
        let silent = matches!(self.state, State::Error | State::None(_));
        self.change(State::Error, false, code != 0 && !silent)
    }

    fn change(&mut self, state: State, alive: bool, notify: bool) -> Outcome {
        let changed = self.state != state || self.alive != alive;
        self.state = state;
        self.alive = alive;
        Outcome {
            changed,
            notify: notify && !self.closing,
        }
    }
}
