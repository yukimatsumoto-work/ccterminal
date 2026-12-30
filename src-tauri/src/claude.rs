//! Claude Code の実行ファイル、版、起動の引数、動作中のセッションの一覧。

use serde_json::Value;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// 版の確認と、動作中の一覧の待ち時間の上限（詳細設計書 4.7）。
pub const TIMEOUT: Duration = Duration::from_secs(5);
/// 状態の知らせに対応する最も古い版（詳細設計書 4.7）。
const FIRST_SUPPORTED: Version = (2, 1, 295);
const FILE: &str = "claude.exe";
/// npm が PATH のフォルダに置く起動用のファイルと、そこから見た実行ファイルの場所。
const NPM_SHIM: &str = "claude.cmd";
const NPM_FILE: &str = r"node_modules\@anthropic-ai\claude-code\bin\claude.exe";
/// 黒い画面を一瞬表示しないための指定。
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub type Version = (u32, u32, u32);

/// 起動の種類。値は会話の番号。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    New { id: String },
    Resume { id: String },
    Fork { from: String, id: String },
}

impl Start {
    pub fn args(&self) -> Vec<OsString> {
        let list: Vec<&str> = match self {
            Start::New { id } => vec!["--session-id", id],
            Start::Resume { id } => vec!["--resume", id],
            Start::Fork { from, id } => {
                vec!["--resume", from, "--fork-session", "--session-id", id]
            }
        };
        list.into_iter().map(Into::into).collect()
    }

    /// 起動した後の会話の番号。
    pub fn id(&self) -> &str {
        match self {
            Start::New { id } | Start::Resume { id } | Start::Fork { id, .. } => id,
        }
    }
}

/// 動作中のセッション。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    pub pid: u32,
    pub id: String,
}

/// 見つかった Claude Code。
#[derive(Clone, Debug)]
pub struct Claude {
    pub program: PathBuf,
    /// 引き継いだ環境変数に追加する分。
    pub env: Vec<(OsString, OsString)>,
    pub timeout: Duration,
}

impl Claude {
    /// PATH の中から探し、ないときは利用者のフォルダの `.local\bin` を確認する。
    pub fn find(path: Option<&OsStr>, home: Option<&Path>) -> Option<Self> {
        let folders = path.map(std::env::split_paths).into_iter().flatten();
        let program = folders
            // 相対パスは、作業フォルダに置かれた別のプログラムを起動するおそれがある
            .filter(|folder| folder.is_absolute())
            .chain(home.map(|home| home.join(r".local\bin")))
            .find_map(|folder| program_in(&folder))?;
        Some(Self {
            program,
            env: Vec::new(),
            timeout: TIMEOUT,
        })
    }

    /// 版。読み取れないときは `None`。
    pub fn version(&self) -> Option<Version> {
        parse_version(&String::from_utf8(self.run(&["--version"])?).ok()?)
    }

    /// 動作中のセッションの一覧。使えない版、失敗、時間切れのときは `None`。
    pub fn agents(&self) -> Option<Vec<Agent>> {
        let rows: Value = serde_json::from_slice(&self.run(&["agents", "--json"])?).ok()?;
        let agent = |row: &Value| {
            Some(Agent {
                pid: row["pid"].as_u64()?.try_into().ok()?,
                id: row["sessionId"].as_str()?.to_owned(),
            })
        };
        Some(rows.as_array()?.iter().filter_map(agent).collect())
    }

    /// 実行し、終了コード0のときの出力を返す。
    fn run(&self, args: &[&str]) -> Option<Vec<u8>> {
        let limit = Instant::now() + self.timeout;
        let mut child = Command::new(&self.program)
            .args(args)
            .envs(self.env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .ok()?;
        let mut stdout = child.stdout.take()?;
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let read = stdout.read_to_end(&mut bytes);
            let _ = sender.send(read.ok().map(|_| bytes));
        });
        let left = || limit.saturating_duration_since(Instant::now());
        let bytes = receiver.recv_timeout(left()).ok().flatten();
        // 出力の終わりの直後に終了するため、短い間隔で確認する
        while bytes.is_some() && !left().is_zero() {
            match child.try_wait() {
                Ok(Some(status)) => return bytes.filter(|_| status.success()),
                Ok(None) => thread::sleep(Duration::from_millis(5)),
                Err(_) => break,
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        None
    }
}

/// フォルダにある Claude Code。npm で導入したものは、黒い画面の部品を通さずに直接起動する。
fn program_in(folder: &Path) -> Option<PathBuf> {
    let program = folder.join(FILE);
    if program.is_file() {
        return Some(program);
    }
    let program = folder.join(NPM_FILE);
    (folder.join(NPM_SHIM).is_file() && program.is_file()).then_some(program)
}

fn parse_version(text: &str) -> Option<Version> {
    let mut parts = text.split_whitespace().next()?.splitn(3, '.');
    let mut number = || {
        let part = parts.next()?;
        // 「335-beta」のような後ろの文字は無視する
        let end = part
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(part.len());
        part[..end].parse().ok()
    };
    Some((number()?, number()?, number()?))
}

/// 状態の知らせに対応する版かどうか。読み取れないときは、新しい版と同じ扱いにする。
pub fn supports_status(version: Option<Version>) -> bool {
    version.is_none_or(|version| version >= FIRST_SUPPORTED)
}
