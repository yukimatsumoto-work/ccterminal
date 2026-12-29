//! 擬似端末の出力をまとめて画面に渡し、表示が追いつかないときは読み取りを待たせる。

use std::mem;
use std::sync::{Condvar, Mutex, MutexGuard};

/// 表示を待つ出力の上限。1つのセッションあたりのバイト数（詳細設計書 4.7）。
pub const LIMIT: usize = 64 * 1024;

#[derive(Default)]
struct State {
    /// まだ送っていない分。
    waiting: Vec<u8>,
    /// 送った後、表示の完了を待っている長さ。
    sent: usize,
    finished: bool,
    discarded: bool,
}

/// 1つのセッションの出力の受け渡し。読み取りと送信は、別のスレッドから呼ぶ。
#[derive(Default)]
pub struct Flow {
    state: Mutex<State>,
    changed: Condvar,
}

impl Flow {
    pub fn new() -> Self {
        Self::default()
    }

    /// 読み取った分を加える。表示を待つ分が上限に達している間は戻らない。
    pub fn push(&self, bytes: &[u8]) {
        let mut state = self.lock();
        if state.discarded {
            return;
        }
        state.waiting.extend_from_slice(bytes);
        self.changed.notify_all();
        let full =
            |state: &mut State| !state.discarded && state.waiting.len() + state.sent >= LIMIT;
        drop(self.changed.wait_while(state, full).unwrap());
    }

    /// 次に送る分。前の分の表示が終わり、出力がたまるまで待つ。`None` は、送る分がもうないこと。
    pub fn next(&self) -> Option<Vec<u8>> {
        let idle = |state: &mut State| {
            let last = state.finished && state.waiting.is_empty();
            !state.discarded && !last && (state.sent > 0 || state.waiting.is_empty())
        };
        let mut state = self.changed.wait_while(self.lock(), idle).unwrap();
        if state.waiting.is_empty() {
            return None;
        }
        state.sent = state.waiting.len();
        Some(mem::take(&mut state.waiting))
    }

    /// 前に送った分の表示が終わったとき。
    pub fn ack(&self) {
        self.lock().sent = 0;
        self.changed.notify_all();
    }

    /// 出力の終わり。残りは、これまでどおり順に渡す。
    pub fn finish(&self) {
        self.lock().finished = true;
        self.changed.notify_all();
    }

    /// 残りを捨て、待っている処理をすべて終える。セッションを閉じるときに使う。
    pub fn discard(&self) {
        let mut state = self.lock();
        state.discarded = true;
        state.waiting = Vec::new();
        drop(state);
        self.changed.notify_all();
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
}
