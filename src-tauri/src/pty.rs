//! 擬似端末での CLI の起動と、出力の読み取り。

use crate::job;
use crate::osc::{Notice, Parser, REPLY};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

/// 1回に読み取る出力の最大（詳細設計書 4.7）。
const READ_SIZE: usize = 16 * 1024;

/// 表示領域の列と行の数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

impl From<Size> for PtySize {
    fn from(size: Size) -> Self {
        // 擬似端末の大きさは、符号つき16ビットの正の数
        let clamp = |value: u16| value.clamp(1, i16::MAX as u16);
        PtySize {
            rows: clamp(size.rows),
            cols: clamp(size.cols),
            pixel_width: 0,
            pixel_height: 0,
        }
    }
}

/// 起動の内容。
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub folder: PathBuf,
    /// 引き継いだ環境変数に追加する分。
    pub env: Vec<(OsString, OsString)>,
    pub size: Size,
    /// 状態の知らせ1件の最大の長さ（バイト）。
    pub notice_limit: usize,
}

/// 擬似端末からの受け取り。どの関数も、届いた順に1つずつ呼ばれる。
pub trait Sink: Send + Sync + 'static {
    /// 状態の知らせ。問い合わせへの返事は、呼ばれる前に送信済み。
    fn notice(&self, notice: Notice);
    /// 加工していない出力。戻るまで、次の読み取りを待つ。
    fn output(&self, bytes: &[u8]);
    /// CLI の終了。すべての出力を渡した後に1回だけ呼ばれる。
    fn exited(&self, code: u32);
}

type Master = Arc<Mutex<Option<Box<dyn MasterPty + Send>>>>;
type Writer = Arc<Mutex<Box<dyn Write + Send>>>;

/// 起動した CLI と擬似端末。
pub struct Pty {
    master: Master,
    writer: Writer,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    pid: Option<u32>,
}

impl Pty {
    pub fn spawn(launch: Launch, sink: Arc<impl Sink>) -> io::Result<Self> {
        let pair = native_pty_system()
            .openpty(launch.size.into())
            .map_err(io::Error::other)?;
        let mut reader = pair.master.try_clone_reader().map_err(io::Error::other)?;
        let writer: Writer = Arc::new(Mutex::new(
            pair.master.take_writer().map_err(io::Error::other)?,
        ));

        let mut command = CommandBuilder::new(&launch.program);
        command.args(&launch.args);
        command.cwd(&launch.folder);
        // 部品の既定では登録情報の値で上書きされるため、アプリの環境変数をそのまま渡す
        command.env_clear();
        for (name, value) in std::env::vars_os().chain(launch.env) {
            command.env(name, value);
        }
        let mut child = pair
            .slave
            .spawn_command(command)
            .map_err(io::Error::other)?;
        drop(pair.slave);
        if let Some(process) = child.as_raw_handle() {
            // 失敗しても使用はできる。アプリの異常終了の後に CLI が残るだけ
            let _ = job::tie_to_app(process);
        }

        let killer = Mutex::new(child.clone_killer());
        let pid = child.process_id();
        let master: Master = Arc::new(Mutex::new(Some(pair.master)));

        let reading = {
            let (writer, sink) = (writer.clone(), sink.clone());
            let mut parser = Parser::new(launch.notice_limit);
            thread::spawn(move || {
                let mut buffer = vec![0; READ_SIZE];
                while let Ok(length) = reader.read(&mut buffer) {
                    if length == 0 {
                        break;
                    }
                    let bytes = &buffer[..length];
                    for notice in parser.feed(bytes) {
                        if notice == Notice::Query {
                            // 終了の直後は送れないことがある。その場合、返事は不要
                            let _ = write(&writer, REPLY);
                        }
                        sink.notice(notice);
                    }
                    sink.output(bytes);
                }
            })
        };
        let closing = master.clone();
        thread::spawn(move || {
            let code = child.wait().map_or(1, |status| status.exit_code());
            // 擬似端末を閉じると、残りの出力の後に読み取りが終わる
            let master = closing.lock().unwrap().take();
            drop(master);
            let _ = reading.join();
            sink.exited(code);
        });

        Ok(Self {
            master,
            writer,
            killer,
            pid,
        })
    }

    /// 起動したプログラムの番号。
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        write(&self.writer, bytes)
    }

    /// 大きさを変更する。CLI の終了後は何もしない。
    pub fn resize(&self, size: Size) -> io::Result<()> {
        match self.master.lock().unwrap().as_ref() {
            Some(master) => master.resize(size.into()).map_err(io::Error::other),
            None => Ok(()),
        }
    }

    /// CLI を停止する。停止の後に `Sink::exited` が呼ばれる。
    pub fn kill(&self) {
        // 終了済みのときは失敗するが、目的は達している
        let _ = self.killer.lock().unwrap().kill();
    }
}

fn write(writer: &Writer, bytes: &[u8]) -> io::Result<()> {
    let mut writer = writer.lock().unwrap();
    writer.write_all(bytes)?;
    writer.flush()
}
