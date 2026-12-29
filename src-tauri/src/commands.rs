//! 画面から呼ばれる命令。引数の受け取りだけを行い、処理は `sessions` などに渡す。

use crate::claude::Claude;
use crate::contract::{
    Closed, ClosedSessions, Error, OpenSavedSession, Opened, ResizeSession, SaveLayout,
    StartSession, Started, Tab, Workspace, WriteInput,
};
use crate::notify::{self, Message};
use crate::pty::Size;
use crate::sessions::{Event, Output, Place, Sessions, QUERY_WAIT};
use serde::de::DeserializeOwned;
use std::env;
use std::path::PathBuf;
use std::thread;
use tauri::ipc::{Channel, CommandArg, CommandItem, InvokeBody, InvokeError, Response};
use tauri::{AppHandle, Emitter, Runtime, State};

/// 命令の引数の全体。項目名は `contract/commands.json` のとおり。
pub struct Args<T>(T);

impl<'de, T: DeserializeOwned, R: Runtime> CommandArg<'de, R> for Args<T> {
    fn from_command(command: CommandItem<'de, R>) -> Result<Self, InvokeError> {
        match command.message.payload() {
            InvokeBody::Json(value) => T::deserialize(value)
                .map(Args)
                .map_err(|error| InvokeError::from(error.to_string())),
            InvokeBody::Raw(_) => Err(InvokeError::from("引数の形式が違う")),
        }
    }
}

/// 利用者のフォルダを使う、セッションの管理。
pub fn sessions<R: Runtime>(app: AppHandle<R>) -> Sessions {
    let folder = |name| PathBuf::from(env::var_os(name).expect("利用者のフォルダが不明"));
    let home = folder("USERPROFILE");
    let place = Place {
        settings: folder("APPDATA").join("ccterminal"),
        records: home.join(r".claude\projects"),
        claude: Box::new(move || Claude::find(env::var_os("PATH").as_deref(), Some(&home))),
        query_wait: QUERY_WAIT,
    };
    Sessions::new(place, Box::new(move |event| send(&app, event)))
}

fn send<R: Runtime>(app: &AppHandle<R>, event: Event) {
    // 画面が閉じた後は届かないが、伝える相手もいない
    let _ = match event {
        Event::SessionState(item) => app.emit("session_state", item),
        Event::SaveFailed(item) => app.emit("save_failed", item),
        Event::Notice {
            tab_id: _,
            project,
            session,
            state,
        } => {
            let app_id = app.config().identifier.clone();
            // Windows の応答を待つ間も、出力の読み取りを止めない
            thread::spawn(move || {
                let message = Message {
                    project: &project,
                    session: &session,
                    state,
                };
                // 通知を使えなくても、状態は画面で分かる
                let _ = notify::show(&app_id, &message, || {});
            });
            Ok(())
        }
    };
}

#[tauri::command(async)]
pub fn load_workspace(sessions: State<Sessions>) -> Workspace {
    sessions.load()
}

#[tauri::command(async)]
pub fn save_layout(sessions: State<Sessions>, args: Args<SaveLayout>) -> Result<(), Error> {
    sessions.save_layout(args.0.projects)
}

/// 出力を、加工しないバイト列で画面に送る。
fn output(channel: Channel<Response>) -> Output {
    Box::new(move |bytes| {
        let _ = channel.send(Response::new(bytes));
    })
}

#[tauri::command(async)]
pub fn start_session(
    sessions: State<Sessions>,
    args: Args<StartSession>,
    output: Channel<Response>,
) -> Result<Started, Error> {
    sessions.start(args.0, self::output(output))
}

#[tauri::command(async)]
pub fn open_saved_session(
    sessions: State<Sessions>,
    args: Args<OpenSavedSession>,
    output: Channel<Response>,
) -> Result<Opened, Error> {
    sessions.open(args.0, self::output(output))
}

// 次の3つは、届いた順に処理するため、別のスレッドに分けない

#[tauri::command]
pub fn ack_output(sessions: State<Sessions>, args: Args<Tab>) {
    sessions.ack(args.0.tab_id);
}

#[tauri::command]
pub fn write_input(sessions: State<Sessions>, args: Args<WriteInput>) -> Result<(), Error> {
    sessions.write_input(args.0.tab_id, &args.0.data)
}

#[tauri::command]
pub fn resize_session(sessions: State<Sessions>, args: Args<ResizeSession>) {
    let ResizeSession { tab_id, cols, rows } = args.0;
    sessions.resize(tab_id, Size { cols, rows });
}

#[tauri::command(async)]
pub fn close_session(sessions: State<Sessions>, args: Args<Tab>) -> Closed {
    sessions.close(args.0.tab_id)
}

#[tauri::command(async)]
pub fn list_closed_sessions(sessions: State<Sessions>) -> ClosedSessions {
    ClosedSessions {
        items: sessions.closed_sessions(),
    }
}

#[tauri::command(async)]
pub fn exit_app(app: AppHandle, sessions: State<Sessions>) {
    sessions.exit();
    app.exit(0);
}
