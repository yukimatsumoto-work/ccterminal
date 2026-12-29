//! 擬似端末の出力から、Claude Code の状態の知らせ（OSC 7501）を取り出す。
//!
//! 出力そのものは変更しない。知らせの文章（`msg`）と種類（`kind`）は使わず、保存もしない。

/// 問い合わせへの返事。
pub const REPLY: &[u8] = b"\x1b]7501;?\x07";

const PREFIX: &[u8] = b"7501;";
const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;

/// Claude Code が知らせる状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reported {
    Idle,
    Working,
    Blocked,
    Done,
    Error,
}

/// 取り出した知らせ。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// 端末が知らせに対応しているかの問い合わせ。
    Query,
    State(Reported),
}

enum Mode {
    Text,
    /// 文字列の外で ESC を受け取った直後。
    Escape,
    /// OSC の中身を保持している間。
    Osc,
    /// OSC の中で ESC を受け取った直後。
    OscEscape,
    /// 対象外の OSC の終わりを待つ間。
    Skip,
    SkipEscape,
}

/// 読み取りの区切りをまたいで知らせを取り出す。
pub struct Parser {
    mode: Mode,
    body: Vec<u8>,
    limit: usize,
}

impl Parser {
    /// `limit` は、知らせ1件の最大の長さ（バイト）。超えた知らせは読み捨てる。
    pub fn new(limit: usize) -> Self {
        Self {
            mode: Mode::Text,
            body: Vec::new(),
            limit,
        }
    }

    /// 読み取った出力を渡し、完結した知らせを届いた順に受け取る。
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Notice> {
        let mut notices = Vec::new();
        for &byte in bytes {
            if let Some(notice) = self.step(byte) {
                notices.push(notice);
            }
        }
        notices
    }

    fn step(&mut self, byte: u8) -> Option<Notice> {
        match self.mode {
            Mode::Text => {
                if byte == ESC {
                    self.mode = Mode::Escape;
                }
            }
            Mode::Escape => self.after_escape(byte),
            Mode::Osc => match byte {
                BEL => return self.finish(),
                ESC => self.mode = Mode::OscEscape,
                CAN | SUB => self.mode = Mode::Text,
                _ => self.keep(byte),
            },
            Mode::OscEscape => {
                if byte == b'\\' {
                    return self.finish();
                }
                self.after_escape(byte);
            }
            Mode::Skip => match byte {
                BEL | CAN | SUB => self.mode = Mode::Text,
                ESC => self.mode = Mode::SkipEscape,
                _ => {}
            },
            // 「ESC \」は終わりの記号。ほかの文字のときは、新しい制御文字の始まりとして扱う
            Mode::SkipEscape => self.after_escape(byte),
        }
        None
    }

    fn after_escape(&mut self, byte: u8) {
        self.mode = match byte {
            b']' => {
                self.body.clear();
                Mode::Osc
            }
            ESC => Mode::Escape,
            _ => Mode::Text,
        };
    }

    fn keep(&mut self, byte: u8) {
        let position = self.body.len();
        let other = PREFIX
            .get(position)
            .is_some_and(|&expected| expected != byte);
        if other || position >= self.limit {
            self.body.clear();
            self.mode = Mode::Skip;
        } else {
            self.body.push(byte);
        }
    }

    fn finish(&mut self) -> Option<Notice> {
        self.mode = Mode::Text;
        let notice = parse(self.body.strip_prefix(PREFIX)?);
        self.body.clear();
        notice
    }
}

fn parse(body: &[u8]) -> Option<Notice> {
    if body == b"?" {
        return Some(Notice::Query);
    }
    // 知らせの文章に「state=」が含まれても、先頭側の項目を優先する
    let state = body
        .split(|&byte| byte == b':')
        .find_map(|field| field.strip_prefix(b"state="))?;
    let reported = match state {
        b"idle" => Reported::Idle,
        b"working" => Reported::Working,
        b"blocked" => Reported::Blocked,
        b"done" => Reported::Done,
        b"error" => Reported::Error,
        _ => return None,
    };
    Some(Notice::State(reported))
}
