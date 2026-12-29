//! プロジェクトとセッションの管理。画面の命令の処理の本体。

use crate::claude::Claude;
use crate::contract::{self, Error, LoadResult, SaveFailed, SavedProject, SessionState, Workspace};
use crate::model;
use crate::store::{Loaded, Project, Settings, Store};
use std::collections::BTreeMap;
use std::io;
use std::mem;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use time::OffsetDateTime;

/// 開始してから問い合わせを待つ時間（詳細設計書 4.7）。
pub const QUERY_WAIT: Duration = Duration::from_secs(10);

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

/// セッションの管理。複製しても、同じものを指す。
#[derive(Clone)]
pub struct Sessions(Arc<Inner>);

struct Inner {
    store: Store,
    #[allow(dead_code)]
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
        self.last_tab += 1;
        self.tabs.insert(self.last_tab, id);
        self.last_tab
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
