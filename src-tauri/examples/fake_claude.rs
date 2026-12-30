//! 試験用の代役。Claude Code と同じ引数と知らせの書式で応答し、通信はしない。
//!
//! 環境変数 `FAKE_CLAUDE_DIR`（ないときは利用者のフォルダの `.claude`）の下のファイルで動きを変える。
//!
//! - `version.txt`: `--version` の出力。`fail` のときは終了コード1
//! - `version_delay_ms`、`agents_delay_ms`、`query_delay_ms`: 応答までの時間（ミリ秒）
//! - `silent`: あるときは、問い合わせも知らせも送らない
//! - `agents_fail`: あるときは、動作中の一覧を終了コード1で終える
//! - `agents.log`: 動作中の一覧を求められた時刻の記録
//! - `live/`: 動作中のセッション。`projects/`: 会話の記録
//!
//! 入力した行による動き: `ask`（許可待ち）、`error`、`work`（Esc まで実行中）、`flood 件数KB`、
//! `stream 秒数`（出力し続けてから完了。入力中の文字は最後の行に残す）、`size`、`where`、`exit 終了コード`、`/exit`、`/clear`。そのほかは応答して完了する。

use serde_json::{json, Value};
use std::ffi::c_void;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{env, fs, process, thread};
use windows::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};

#[repr(C)]
#[derive(Default)]
struct ScreenInfo {
    size: [i16; 2],
    cursor: [i16; 2],
    attributes: u16,
    /// 左、上、右、下
    window: [i16; 4],
    maximum: [i16; 2],
}

#[link(name = "kernel32")]
extern "system" {
    fn GetStdHandle(id: u32) -> *mut c_void;
    fn SetConsoleMode(handle: *mut c_void, mode: u32) -> i32;
    fn GetConsoleScreenBufferInfo(handle: *mut c_void, info: *mut ScreenInfo) -> i32;
}

const STDIN: u32 = -10i32 as u32;
const STDOUT: u32 = -11i32 as u32;

struct Home(PathBuf);

impl Home {
    fn find() -> Self {
        let folder = env::var_os("FAKE_CLAUDE_DIR")
            .map(PathBuf::from)
            .or_else(|| env::var_os("USERPROFILE").map(|home| Path::new(&home).join(".claude")))
            .expect("置き場所がない");
        Self(folder)
    }

    fn has(&self, name: &str) -> bool {
        self.0.join(name).exists()
    }

    fn wait(&self, name: &str) {
        let text = fs::read_to_string(self.0.join(name)).unwrap_or_default();
        thread::sleep(Duration::from_millis(text.trim().parse().unwrap_or(0)));
    }

    /// 会話の記録を、すべてのプロジェクトのフォルダから探す。
    fn record(&self, id: &str) -> Option<PathBuf> {
        fs::read_dir(self.0.join("projects"))
            .ok()?
            .flatten()
            .map(|folder| folder.path().join(format!("{id}.jsonl")))
            .find(|path| path.is_file())
    }

    fn write_record(&self, id: &str) {
        if self.record(id).is_some() {
            return;
        }
        let folder = env::current_dir().unwrap();
        let name: String = folder
            .to_string_lossy()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let target = self.0.join("projects").join(name);
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join(format!("{id}.jsonl")), "{}\n").unwrap();
    }

    fn live(&self) -> PathBuf {
        self.0.join("live").join(format!("{}.json", process::id()))
    }

    fn write_live(&self, id: &str) {
        fs::create_dir_all(self.0.join("live")).unwrap();
        let row = json!({
            "pid": process::id(),
            "cwd": env::current_dir().unwrap(),
            "kind": "interactive",
            "sessionId": id,
            "status": "idle",
        });
        fs::write(self.live(), row.to_string()).unwrap();
    }
}

fn is_running(pid: u64) -> bool {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid as u32) else {
            return false;
        };
        let running = WaitForSingleObject(handle, 0) == WAIT_TIMEOUT;
        let _ = CloseHandle(handle);
        running
    }
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
}

fn print_agents(home: &Home) {
    let start = now_ms();
    home.wait("agents_delay_ms");
    if home.has("agents_fail") {
        process::exit(1);
    }
    let rows: Vec<Value> = fs::read_dir(home.0.join("live"))
        .map(|files| {
            files
                .flatten()
                .filter_map(|file| serde_json::from_slice(&fs::read(file.path()).ok()?).ok())
                .filter(|row: &Value| row["pid"].as_u64().is_some_and(is_running))
                .collect()
        })
        .unwrap_or_default();
    println!("{}", Value::from(rows));
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.0.join("agents.log"))
        .unwrap();
    writeln!(log, "{start} {}", now_ms()).unwrap();
}

fn send(text: &str) {
    let mut out = std::io::stdout().lock();
    out.write_all(text.as_bytes()).unwrap();
    out.flush().unwrap();
}

/// `stream` の間の、入力中の文字。出力していないときは `None`。
static TYPING: Mutex<Option<String>> = Mutex::new(None);

/// 決めた秒数だけ、0.1秒ごとに1行を出し続ける。中断されたときは、知らせを送らずに終える。
fn stream(seconds: u64, replied: bool) {
    let end = Instant::now() + Duration::from_secs(seconds);
    for number in 1.. {
        thread::sleep(Duration::from_millis(100));
        let mut typing = TYPING.lock().unwrap();
        let Some(text) = typing.as_ref() else { return };
        if Instant::now() < end {
            send(&format!(
                "\r\x1b[K出力 {number} {}\r\n{text}",
                "0123456789".repeat(6)
            ));
            continue;
        }
        send(&format!("\r\x1b[K出力の終わり\r\n{text}"));
        if replied {
            send("\x1b]7501;state=done:app=claude-code\x07");
        }
        *typing = None;
        return;
    }
}

struct Session {
    home: Home,
    id: String,
    /// 問い合わせへの返事を受け取った後だけ、知らせを送る。
    replied: bool,
    blocked: bool,
}

impl Session {
    fn state(&self, state: &str) {
        if self.replied {
            send(&format!("\x1b]7501;state={state}:app=claude-code\x07"));
        }
    }

    fn exit(&self, code: i32) -> ! {
        if self.replied {
            send("\x1b]7501;state=clear\x07");
        }
        let _ = fs::remove_file(self.home.live());
        process::exit(code)
    }

    fn line(&mut self, line: &str) {
        if self.blocked {
            self.blocked = false;
            self.state("working");
            send(&format!("回答: {line}\r\n"));
            self.state("done");
            return;
        }
        let (command, value) = line.split_once(' ').unwrap_or((line, ""));
        match command {
            "/exit" => self.exit(0),
            "exit" => self.exit(value.parse().unwrap_or(0)),
            "/clear" => {
                self.id = uuid::Uuid::new_v4().to_string();
                self.home.write_live(&self.id);
                send(&format!("消去: {}\r\n", self.id));
                self.state("idle");
                return;
            }
            _ => {}
        }
        self.state("working");
        self.home.write_record(&self.id);
        match command {
            "work" => {
                send("実行中\r\n");
                return;
            }
            "ask" => {
                send("許可しますか\r\n");
                self.blocked = true;
                if self.replied {
                    send("\x1b]7501;state=blocked:app=claude-code:kind=permission:msg=確認\x07");
                }
                return;
            }
            "error" => {
                send("通信の失敗\r\n");
                self.state("error");
                return;
            }
            "flood" => {
                let row = format!("{}\r\n", "0123456789".repeat(10));
                let count = value.parse::<usize>().unwrap_or(0) * 1024 / row.len();
                for chunk in vec![row; count].chunks(80) {
                    send(&chunk.concat());
                }
                send("出力の終わり\r\n");
            }
            "stream" => {
                *TYPING.lock().unwrap() = Some(String::new());
                let (seconds, replied) = (value.parse().unwrap_or(0), self.replied);
                thread::spawn(move || stream(seconds, replied));
                return;
            }
            "size" => {
                let mut info = ScreenInfo::default();
                unsafe { GetConsoleScreenBufferInfo(GetStdHandle(STDOUT), &mut info) };
                let [left, top, right, bottom] = info.window;
                send(&format!(
                    "大きさ: {}x{}\r\n",
                    right - left + 1,
                    bottom - top + 1
                ));
            }
            "where" => send(&format!(
                "場所: {}\r\n",
                env::current_dir().unwrap().display()
            )),
            _ => send(&format!("受信: {line}\r\n")),
        }
        self.state("done");
    }

    fn run(&mut self) {
        let silent = self.home.has("silent") || is_old(&self.home);
        self.home.wait("query_delay_ms");
        if !silent {
            send("\x1b]7501;?\x07");
        }
        let mut line = String::new();
        let mut buffer = [0u8; 4096];
        let mut pending = Vec::new();
        loop {
            let length = std::io::stdin().read(&mut buffer).unwrap_or(0);
            if length == 0 {
                self.exit(0);
            }
            pending.extend_from_slice(&buffer[..length]);
            let text = match String::from_utf8(std::mem::take(&mut pending)) {
                Ok(text) => text,
                Err(error) => {
                    pending = error.into_bytes();
                    continue;
                }
            };
            let mut rest = text.as_str();
            while let Some(c) = rest.chars().next() {
                if let Some(body) = rest.strip_prefix("\x1b]") {
                    let end = body.find(['\x07', '\x1b']).unwrap_or(body.len());
                    if &body[..end] == "7501;?" && !self.replied {
                        self.replied = true;
                        self.state("idle");
                    }
                    let after = &body[end..];
                    rest = after
                        .strip_prefix("\x1b\\")
                        .or(after.strip_prefix('\x07'))
                        .unwrap_or("");
                    continue;
                }
                rest = &rest[c.len_utf8()..];
                let mut typing = TYPING.lock().unwrap();
                if let Some(text) = typing.as_mut().filter(|_| !matches!(c, '\r' | '\x1b')) {
                    if matches!(c, '\x08' | '\x7f') {
                        line.pop();
                    } else {
                        line.push(c);
                    }
                    text.clone_from(&line);
                    continue;
                }
                *typing = None;
                drop(typing);
                match c {
                    '\r' => self.line(&std::mem::take(&mut line)),
                    '\x1b' => {
                        self.blocked = false;
                        send("中断\r\n");
                        self.state("idle");
                    }
                    '\x08' | '\x7f' => {
                        line.pop();
                    }
                    _ => {
                        line.push(c);
                        send(&c.to_string());
                    }
                }
            }
        }
    }
}

fn version(home: &Home) -> String {
    fs::read_to_string(home.0.join("version.txt")).unwrap_or("2.1.335 (Claude Code)".into())
}

/// 知らせに対応していない版かどうか。
fn is_old(home: &Home) -> bool {
    let text = version(home);
    let numbers: Vec<u32> = text
        .split_whitespace()
        .next()
        .unwrap_or("")
        .split('.')
        .filter_map(|part| part.parse().ok())
        .collect();
    numbers.len() == 3 && numbers < vec![2, 1, 295]
}

fn main() {
    let home = Home::find();
    let args: Vec<String> = env::args().skip(1).collect();
    if args == ["--version"] {
        home.wait("version_delay_ms");
        let text = version(&home);
        if text.trim() == "fail" {
            process::exit(1);
        }
        println!("{}", text.trim());
        return;
    }
    if args == ["agents", "--json"] {
        return print_agents(&home);
    }

    let value = |name: &str| {
        let at = args.iter().position(|arg| arg == name)?;
        args.get(at + 1).cloned()
    };
    let (new, resume) = (value("--session-id"), value("--resume"));
    if let Some(id) = &resume {
        if home.record(id).is_none() {
            println!("No conversation found with session ID: {id}");
            process::exit(1);
        }
    }
    if let Some(id) = &new {
        if home.record(id).is_some() {
            println!("Error: Session ID {id} is already in use.");
            process::exit(1);
        }
    }
    let fork = args.iter().any(|arg| arg == "--fork-session");
    let id = if fork { new } else { resume.clone().or(new) }.expect("会話の番号がない");

    unsafe {
        // 文字をそのまま受け取り（ENABLE_VIRTUAL_TERMINAL_INPUT）、制御文字を画面へ送る
        SetConsoleMode(GetStdHandle(STDIN), 0x0200);
        SetConsoleMode(GetStdHandle(STDOUT), 0x0001 | 0x0004);
    }
    if fork {
        home.write_record(&id);
    }
    home.write_live(&id);
    let mode = match (fork, resume.is_some()) {
        (true, _) => "分岐",
        (_, true) => "再開",
        _ => "開始",
    };
    send(&format!("{mode}: {id}\r\n"));
    Session {
        home,
        id,
        replied: false,
        blocked: false,
    }
    .run();
}
