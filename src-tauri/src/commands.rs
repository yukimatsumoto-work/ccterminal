//! 画面から呼ばれる命令。引数の受け取りだけを行い、処理は `sessions` などに渡す。

use crate::claude::Claude;
use crate::contract::{
    CheckFolder, Closed, ClosedSessions, Entry, Error, Folder, FolderChanged, History, ListFolder,
    ListHistory, OpenPath, OpenSavedSession, Opened, PickedFolder, ResizeSession, SaveLayout,
    StartSession, Started, Tab, WatchFolders, Workspace, WriteInput,
};
use crate::folder::{self, FolderError, OpenError};
use crate::notify::{self, Message};
use crate::pty::Size;
use crate::record;
use crate::sessions::{Event, Output, Place, Sessions, QUERY_WAIT};
use crate::watch::Watch;
use serde::de::DeserializeOwned;
use std::env;
use std::path::{Path, PathBuf};
use std::thread;
use tauri::ipc::{Channel, CommandArg, CommandItem, InvokeBody, InvokeError, Response};
use tauri::{AppHandle, Emitter, Manager, Runtime, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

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
        records: record::folder(env::var_os("CLAUDE_CONFIG_DIR"), &home),
        claude: Box::new(move || Claude::find(env::var_os("PATH").as_deref(), Some(&home))),
        query_wait: QUERY_WAIT,
    };
    Sessions::new(place, Box::new(move |event| send(&app, event)))
}

/// ウィンドウを前面に出す。
pub fn show_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        // 前面に出せないときも、Windows がタスクバーで知らせる
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// 変化を画面に知らせる、フォルダの監視。
pub fn watch<R: Runtime>(app: AppHandle<R>) -> Watch {
    Watch::new(move |folders| {
        let _ = app.emit("folder_changed", FolderChanged { folders });
    })
}

fn send<R: Runtime>(app: &AppHandle<R>, event: Event) {
    // 画面が閉じた後は届かないが、伝える相手もいない
    let _ = match event {
        Event::SessionState(item) => app.emit("session_state", item),
        Event::SaveFailed(item) => app.emit("save_failed", item),
        Event::Notice {
            tab_id,
            project,
            session,
            state,
        } => {
            let app = app.clone();
            // Windows の応答を待つ間も、出力の読み取りを止めない
            thread::spawn(move || {
                let message = Message {
                    project: &project,
                    session: &session,
                    state,
                };
                // 通知を使えなくても、状態は画面で分かる
                let clicked = app.clone();
                let _ = notify::show(&app.config().identifier, &message, move || {
                    show_window(&clicked);
                    let _ = clicked.emit("focus_session", Tab { tab_id });
                });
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
pub fn list_history(sessions: State<Sessions>, args: Args<ListHistory>) -> History {
    History {
        items: sessions.history(&args.0.project_path),
    }
}

#[tauri::command(async)]
pub fn exit_app(app: AppHandle, sessions: State<Sessions>) {
    sessions.exit();
    app.exit(0);
}

#[tauri::command(async)]
pub fn pick_folder(app: AppHandle, window: WebviewWindow) -> PickedFolder {
    let picked = app
        .dialog()
        .file()
        .set_parent(&window)
        .blocking_pick_folder();
    PickedFolder {
        path: picked.and_then(|path| path.into_path().ok()),
    }
}

#[tauri::command(async)]
pub fn check_folder(args: Args<CheckFolder>) -> Result<(), Error> {
    Ok(folder::check(&args.0.path)?)
}

/// フォルダの表示の命令を、開いているプロジェクトに限る。
fn check_project(sessions: &Sessions, folder: &Path) -> Result<(), Error> {
    if sessions.has_project(folder) {
        Ok(())
    } else {
        Err(Error::OutsideProject)
    }
}

#[tauri::command(async)]
pub fn list_folder(sessions: State<Sessions>, args: Args<ListFolder>) -> Result<Folder, Error> {
    let request = args.0;
    check_project(&sessions, &request.project_path)?;
    let list = folder::list(
        &request.project_path,
        &request.relative_path,
        request.show_hidden,
    )?;
    let entries = list.into_iter().map(|entry| Entry {
        name: entry.name,
        is_folder: entry.is_folder,
        hidden: entry.hidden,
    });
    Ok(Folder {
        entries: entries.collect(),
    })
}

#[tauri::command(async)]
pub fn watch_folders(
    sessions: State<Sessions>,
    watch: State<Watch>,
    args: Args<WatchFolders>,
) -> Result<(), Error> {
    let request = args.0;
    // 空のときは監視の終わりで、開いているプロジェクトがないこともある
    if !request.folders.is_empty() {
        check_project(&sessions, &request.project_path)?;
    }
    Ok(watch.set(&request.project_path, &request.folders)?)
}

#[tauri::command(async)]
pub fn open_in_explorer(sessions: State<Sessions>, args: Args<OpenPath>) -> Result<(), Error> {
    open(&sessions, &args.0, true)
}

#[tauri::command(async)]
pub fn open_with_default_app(sessions: State<Sessions>, args: Args<OpenPath>) -> Result<(), Error> {
    open(&sessions, &args.0, false)
}

fn open(sessions: &Sessions, target: &OpenPath, is_folder: bool) -> Result<(), Error> {
    check_project(sessions, &target.project_path)?;
    let start = |path: &Path| tauri_plugin_opener::open_path(path, None::<&str>).is_ok();
    folder::open(
        &target.project_path,
        &target.relative_path,
        is_folder,
        start,
    )
    .map_err(|error| match error {
        OpenError::Folder(FolderError::Outside) => Error::OutsideProject,
        OpenError::Folder(FolderError::NotFound) if is_folder => Error::FolderNotFound,
        OpenError::Folder(FolderError::NotFound) => Error::FileNotFound,
        OpenError::Blocked => Error::FileBlocked,
        OpenError::Folder(FolderError::Denied) | OpenError::Failed => Error::OpenFailed,
    })
}
