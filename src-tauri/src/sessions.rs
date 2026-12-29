//! プロジェクトとセッションの管理。画面の命令の処理の本体。

use crate::claude::{self, Claude, Start};
use crate::contract::{
    self, Error, LoadResult, SaveFailed, SavedProject, SessionState, StartSession, Started,
    Workspace,
};
use crate::flow::Flow;
use crate::folder::{self, FolderError};
use crate::model;
use crate::osc::Notice;
use crate::pty::{Launch, Pty, Sink, Size};
use crate::status::Status;
use crate::store::{Layout, Loaded, Project, Session, Settings, Store};
use std::collections::BTreeMap;
use std::io;
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;
use time::OffsetDateTime;
use uuid::Uuid;

/// 開始してから問い合わせを待つ時間（詳細設計書 4.7）。
pub const QUERY_WAIT: Duration = Duration::from_secs(10);
/// 状態の知らせ1件の最大の長さ（詳細設計書 4.7）。
const NOTICE_LIMIT: usize = 64 * 1024;

/// 使う場所と Claude Code。
pub struct Place {
    /// 設定ファイルのフォルダ。
    pub settings: PathBuf,
    /// 会話の記録のフォルダ（`.claude/projects`）。
    pub records: PathBuf,
    pub claude: Box<dyn Fn() -> Option<Claude> + Send + Sync>,
    pub query_wait: Duration,
}

/// 画面と Windows への知らせ。
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    SessionState(SessionState),
    SaveFailed(SaveFailed),
    /// Windows の通知。
    Notice {
        tab_id: u32,
        project: String,
        session: String,
        state: &'static str,
    },
}

/// 知らせの送り先。
pub type Screen = Box<dyn Fn(Event) + Send + Sync>;

/// 出力の送り先。表示が終わるまで、次の分は送らない。
pub type Output = Box<dyn FnMut(Vec<u8>) + Send>;

/// セッションの管理。複製しても、同じものを指す。
#[derive(Clone)]
pub struct Sessions(Arc<Inner>);

struct Inner {
    store: Store,
    place: Place,
    screen: Screen,
    data: Mutex<Data>,
    /// 直前の保存に失敗したか。保存は同時に1件だけ。
    save_failed: Mutex<bool>,
}

#[derive(Default)]
struct Data {
    settings: Settings,
    /// 画面に渡したセッションの番号と、会話の番号。
    tabs: BTreeMap<u32, String>,
    last_tab: u32,
    /// 起動した CLI。終了した後も、開き直すか閉じるまで残る。
    live: BTreeMap<u32, Arc<Live>>,
}

/// 起動した CLI 1つ。
///
/// `running` と `Data` の両方を使うときは、必ず `running` を先にロックする。
struct Live {
    flow: Flow,
    running: Mutex<Running>,
}

struct Running {
    status: Status,
    pty: Option<Arc<Pty>>,
}

/// 起動の内容のうち、CLI によらない部分。
struct Opening {
    tab_id: u32,
    folder: PathBuf,
    size: Size,
    output: Output,
}

/// 擬似端末からの受け取り口。
struct Link {
    live: Arc<Live>,
}

impl Sink for Link {
    fn notice(&self, _notice: Notice) {}

    fn output(&self, bytes: &[u8]) {
        self.live.flow.push(bytes);
    }

    fn exited(&self, code: u32) {
        self.live.flow.finish();
        self.live.running.lock().unwrap().status.on_exit(code);
    }
}

impl From<FolderError> for Error {
    fn from(error: FolderError) -> Self {
        match error {
            FolderError::NotFound => Error::FolderNotFound,
            FolderError::Denied => Error::FolderDenied,
            FolderError::Outside => Error::OutsideProject,
        }
    }
}

impl Sessions {
    pub fn new(place: Place, screen: Screen) -> Self {
        Self(Arc::new(Inner {
            store: Store::new(&place.settings),
            place,
            screen,
            data: Mutex::default(),
            save_failed: Mutex::default(),
        }))
    }

    fn data(&self) -> MutexGuard<'_, Data> {
        self.0.data.lock().unwrap()
    }

    /// 保存データの読み取り。起動時に1回だけ呼ぶ。
    pub fn load(&self) -> Workspace {
        let (result, broken_file, read) = match self.0.store.load() {
            Loaded::Ok(settings) => (LoadResult::Ok, None, settings),
            Loaded::None => (LoadResult::None, None, Settings::default()),
            Loaded::Broken(name) => (LoadResult::Broken, name, Settings::default()),
        };
        let mut settings = read.clone();
        model::repair(&mut settings);
        model::expire(&mut settings.closed_sessions, OffsetDateTime::now_utc());
        let changed = settings != read;

        let mut data = self.data();
        data.tabs.clear();
        for project in &settings.projects {
            for session in &project.sessions {
                data.add_tab(session.conversation_id.clone());
            }
        }
        data.settings = settings;
        let projects = data.view();
        drop(data);
        if changed {
            self.save();
        }
        Workspace {
            projects,
            result,
            broken_file,
        }
    }

    /// 新しいセッションの開始。起動に成功した後に保存する。
    pub fn start(&self, request: StartSession, output: Output) -> Result<Started, Error> {
        folder::check(&request.project_path)?;
        let claude = (self.0.place.claude)().ok_or(Error::CliNotFound)?;
        let supported = claude::supports_status(claude.version());
        let id = Uuid::new_v4().to_string();
        let opening = Opening {
            tab_id: self.data().reserve_tab(),
            folder: request.project_path.clone(),
            size: Size {
                cols: request.cols,
                rows: request.rows,
            },
            output,
        };
        let started = self.launch(
            &claude,
            supported,
            &Start::New { id: id.clone() },
            opening,
            |data, tab_id| data.add_session(tab_id, id, &request.project_path),
        )?;
        self.save();
        Ok(started)
    }

    /// CLI を起動し、成功したときだけ `register` で保存データに反映する。`register` は名前を返す。
    fn launch(
        &self,
        claude: &Claude,
        supported: bool,
        start: &Start,
        opening: Opening,
        register: impl FnOnce(&mut Data, u32) -> String,
    ) -> Result<Started, Error> {
        let Opening {
            tab_id,
            folder,
            size,
            mut output,
        } = opening;
        let live = Arc::new(Live {
            flow: Flow::new(),
            running: Mutex::new(Running {
                status: Status::start(supported),
                pty: None,
            }),
        });
        // 反映が終わるまで、CLI からの知らせの処理を待たせる
        let mut running = live.running.lock().unwrap();
        let launch = Launch {
            program: claude.program.clone(),
            args: start.args(),
            folder,
            env: claude.env.clone(),
            size,
            notice_limit: NOTICE_LIMIT,
        };
        let link = Arc::new(Link { live: live.clone() });
        let pty = Pty::spawn(launch, link).map_err(|_| Error::SpawnFailed)?;
        running.pty = Some(Arc::new(pty));

        let sending = live.clone();
        thread::spawn(move || {
            while let Some(bytes) = sending.flow.next() {
                output(bytes);
            }
        });
        let mut data = self.data();
        let name = register(&mut data, tab_id);
        data.live.insert(tab_id, live.clone());
        let (state, reason) = contract::state(running.status.state());
        Ok(Started {
            tab_id,
            name,
            state,
            reason,
        })
    }

    /// 出力の表示が終わったとき。
    pub fn ack(&self, tab_id: u32) {
        if let Some(live) = self.live(tab_id) {
            live.flow.ack();
        }
    }

    /// 入力した文字を CLI に送る。
    pub fn write_input(&self, tab_id: u32, text: &str) -> Result<(), Error> {
        self.pty(tab_id)
            .and_then(|pty| pty.write(text.as_bytes()).ok())
            .ok_or(Error::SessionEnded)
    }

    /// 表示領域の大きさを CLI に伝える。終了した後は何もしない。
    pub fn resize(&self, tab_id: u32, size: Size) {
        if let Some(pty) = self.pty(tab_id) {
            // 直前に終了したときだけ失敗する
            let _ = pty.resize(size);
        }
    }

    fn live(&self, tab_id: u32) -> Option<Arc<Live>> {
        self.data().live.get(&tab_id).cloned()
    }

    /// 動作中の CLI の擬似端末。
    fn pty(&self, tab_id: u32) -> Option<Arc<Pty>> {
        let live = self.live(tab_id)?;
        let running = live.running.lock().unwrap();
        running.pty.clone().filter(|_| running.status.alive())
    }

    /// 画面で変えた並び順、名前、分割の配置、選択の保存。
    pub fn save_layout(&self, projects: Vec<SavedProject>) -> Result<(), Error> {
        self.data().apply(projects);
        self.write().map_err(|_| Error::SaveFailed)
    }

    /// Rust 側の契機での保存。続けて失敗したときは、最初の1回だけ画面に知らせる。
    pub fn save(&self) {
        let failed_before = *self.0.save_failed.lock().unwrap();
        if let Err(error) = self.write() {
            if !failed_before {
                let message = match error.kind() {
                    io::ErrorKind::StorageFull => "storage_full",
                    io::ErrorKind::PermissionDenied => "permission_denied",
                    _ => "other",
                };
                (self.0.screen)(Event::SaveFailed(SaveFailed {
                    message: message.into(),
                }));
            }
        }
    }

    fn write(&self) -> io::Result<()> {
        let mut failed = self.0.save_failed.lock().unwrap();
        // 順番を待った後の内容を書くため、最後の保存が必ず最新になる
        let settings = self.data().settings.clone();
        let result = self.0.store.save(&settings);
        *failed = result.is_err();
        result
    }
}

impl Data {
    fn add_tab(&mut self, id: String) -> u32 {
        let tab_id = self.reserve_tab();
        self.tabs.insert(tab_id, id);
        tab_id
    }

    fn reserve_tab(&mut self) -> u32 {
        self.last_tab += 1;
        self.last_tab
    }

    /// 同じフォルダのプロジェクトに加える。ないときは、プロジェクトを作る。
    fn add_session(&mut self, tab_id: u32, id: String, folder: &Path) -> String {
        self.tabs.insert(tab_id, id.clone());
        let projects = &mut self.settings.projects;
        let at = projects
            .iter()
            .position(|project| model::same_folder(&project.path, folder));
        let at = at.unwrap_or_else(|| {
            projects.push(Project {
                path: folder.into(),
                name: model::project_name(folder),
                sessions: Vec::new(),
                layout: Layout {
                    panes: vec![id.clone()],
                    active: id.clone(),
                    col_ratio: 0.5,
                    row_ratio: 0.5,
                },
            });
            projects.len() - 1
        });
        let sessions = &mut projects[at].sessions;
        let name = model::next_session_name(sessions.iter().map(|s| s.name.as_str()));
        sessions.push(Session {
            conversation_id: id,
            name: name.clone(),
            has_conversation: false,
        });
        self.settings.active_project.get_or_insert(at);
        name
    }

    fn tab_of(&self, id: &str) -> Option<u32> {
        let mut tabs = self.tabs.iter();
        tabs.find(|(_, known)| *known == id).map(|(tab, _)| *tab)
    }

    fn view(&self) -> Vec<contract::Project> {
        let active = self.settings.active_project;
        let projects = self.settings.projects.iter().enumerate();
        projects
            .map(|(at, project)| contract::Project {
                path: project.path.clone(),
                name: project.name.clone(),
                active: active == Some(at),
                sessions: project
                    .sessions
                    .iter()
                    .filter_map(|session| {
                        Some(contract::Session {
                            tab_id: self.tab_of(&session.conversation_id)?,
                            name: session.name.clone(),
                        })
                    })
                    .collect(),
                layout: contract::Layout {
                    panes: project
                        .layout
                        .panes
                        .iter()
                        .filter_map(|id| self.tab_of(id))
                        .collect(),
                    active: self.tab_of(&project.layout.active).unwrap_or_default(),
                    col_ratio: project.layout.col_ratio,
                    row_ratio: project.layout.row_ratio,
                },
            })
            .collect()
    }

    /// 画面の内容を反映する。画面がまだ知らないセッションは、後ろに残す。
    fn apply(&mut self, saved: Vec<SavedProject>) {
        let mut rest = mem::take(&mut self.settings.projects);
        let selected = self
            .settings
            .active_project
            .and_then(|at| rest.get(at))
            .map(|project| project.path.clone());
        let mut projects = Vec::new();
        let mut active = None;
        for item in saved {
            let Some(at) = self.position(&rest, &item) else {
                continue;
            };
            if item.active {
                active = Some(projects.len());
            }
            projects.push(self.merge(rest.remove(at), item));
        }
        projects.append(&mut rest);
        self.settings.active_project = active.or_else(|| {
            projects
                .iter()
                .position(|p| Some(&p.path) == selected.as_ref())
        });
        self.settings.projects = projects;
        model::repair(&mut self.settings);
    }

    fn position(&self, projects: &[Project], item: &SavedProject) -> Option<usize> {
        item.sessions.iter().find_map(|session| {
            let id = self.tabs.get(&session.tab_id)?;
            projects
                .iter()
                .position(|project| project.sessions.iter().any(|s| s.conversation_id == *id))
        })
    }

    fn merge(&self, mut project: Project, item: SavedProject) -> Project {
        let mut rest = mem::take(&mut project.sessions);
        for saved in item.sessions {
            let id = self.tabs.get(&saved.tab_id);
            let Some(at) = rest.iter().position(|s| Some(&s.conversation_id) == id) else {
                continue;
            };
            let mut session = rest.remove(at);
            session.name = saved.name;
            project.sessions.push(session);
        }
        project.sessions.append(&mut rest);
        project.name = item.name;
        let layout = &mut project.layout;
        let ids = item
            .layout
            .panes
            .iter()
            .filter_map(|tab| self.tabs.get(tab));
        layout.panes = ids.cloned().collect();
        layout.active = self
            .tabs
            .get(&item.layout.active)
            .cloned()
            .unwrap_or_default();
        layout.col_ratio = item.layout.col_ratio;
        layout.row_ratio = item.layout.row_ratio;
        project
    }
}
