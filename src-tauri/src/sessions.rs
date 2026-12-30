//! プロジェクトとセッションの管理。画面の命令の処理の本体。

use crate::claude::{self, Agent, Claude, Start};
use crate::contract::{
    self, Closed, Error, HistoryItem, LoadResult, Mode, OpenNotice, OpenResult, OpenSavedSession,
    Opened, SaveFailed, SavedProject, SessionState, StartSession, Started, Target, Workspace,
};
use crate::flow::Flow;
use crate::folder::{self, FolderError};
use crate::model;
use crate::osc::{Notice, Reported};
use crate::pty::{Launch, Pty, Sink, Size};
use crate::record::{self, Record};
use crate::resume::{self, Decision, Situation, Source};
use crate::status::{Outcome, Status};
use crate::store::{ClosedSession, Layout, Loaded, Project, Session, Settings, Store};
use std::collections::BTreeMap;
use std::io;
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::thread;
use std::time::{Duration, Instant};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;
use uuid::Uuid;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};

/// 開始してから問い合わせを待つ時間（詳細設計書 4.7）。
pub const QUERY_WAIT: Duration = Duration::from_secs(10);
/// 状態の知らせ1件の最大の長さ（詳細設計書 4.7）。
const NOTICE_LIMIT: usize = 64 * 1024;
/// 停止した CLI の終了を待つ時間の上限（ミリ秒）。
const STOP_WAIT: u32 = 5000;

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
    /// 起動時の復元で1回だけ確認した、状態の知らせへの対応と、動作中の一覧。
    startup: Mutex<Option<(bool, Vec<Agent>)>>,
    /// CLI の起動の間は読み取り、画面の再読み込みの後始末の間は書き込みで持つ。
    opening: RwLock<()>,
    /// 動作中の一覧の確認は、同時に1件だけ。
    asking: Mutex<()>,
    follow: Mutex<Follow>,
}

/// 応答の完了ごとの、会話の番号の確認の予定。
#[derive(Default)]
struct Follow {
    running: bool,
    /// 確認の間に、次の依頼が来た。
    again: bool,
}

#[derive(Default)]
struct Data {
    settings: Settings,
    /// 画面に渡したセッションの番号と、会話の番号。
    tabs: BTreeMap<u32, String>,
    last_tab: u32,
    /// 画面に渡した履歴の、会話の番号とフォルダと名前。保存しない。
    shown: BTreeMap<String, (PathBuf, Option<String>)>,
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
    size: Size,
}

/// 起動の内容。
struct Opening {
    tab_id: u32,
    claude: Claude,
    /// 状態の知らせに対応する版かどうか。
    supported: bool,
    start: Start,
    folder: PathBuf,
    size: Size,
    /// 開始の直後に失敗したとき、新しい会話で1回だけ開始する。
    retry_new: bool,
}

/// 再開するセッションの、保存データの内容。
struct Saved {
    id: String,
    /// 履歴の名前のない会話は None。連番の名前を付ける。
    name: Option<String>,
    has_conversation: bool,
    folder: PathBuf,
    /// 一覧からの再開のときの、閉じた時点のプロジェクト名。
    project: Option<String>,
}

/// 擬似端末からの受け取り口。
struct Link {
    sessions: Sessions,
    tab_id: u32,
    live: Arc<Live>,
    /// 問い合わせか知らせが届いた。
    heard: AtomicBool,
    started: Instant,
    /// やり直しに使う起動の内容。
    retry: Mutex<Option<Opening>>,
}

impl Link {
    /// 開始の直後に失敗したとき、同じ場所で新しい会話を開始する。開始したときは true。
    fn start_again(&self, code: u32) -> bool {
        let Some(mut opening) = self.retry.lock().unwrap().take() else {
            return false;
        };
        let failed_at_start = code != 0
            && !self.heard.load(Ordering::Relaxed)
            && self.started.elapsed() < self.sessions.0.place.query_wait;
        let mut running = self.live.running.lock().unwrap();
        if !failed_at_start || self.names().is_none() {
            return false;
        }
        let id = Uuid::new_v4().to_string();
        opening.start = Start::New { id: id.clone() };
        opening.size = running.size;
        opening.retry_new = false;
        if self
            .sessions
            .spawn(opening, &self.live, &mut running)
            .is_err()
        {
            return false;
        }
        self.sessions.data().replace(self.tab_id, id, None, false);
        drop(running);
        self.sessions.save();
        true
    }

    /// 状態を更新し、変わったときだけ画面に知らせる。
    fn update(&self, change: impl FnOnce(&mut Status) -> Outcome) {
        // 知らせの順番を守るため、送り終わるまでロックを持つ
        let mut running = self.live.running.lock().unwrap();
        let outcome = change(&mut running.status);
        let Some((project, session)) = self.names() else {
            return;
        };
        let status = &running.status;
        let screen = &self.sessions.0.screen;
        if outcome.changed {
            let (state, reason) = contract::state(status.state());
            screen(Event::SessionState(SessionState {
                tab_id: self.tab_id,
                state,
                alive: status.alive(),
                reason,
            }));
        }
        if outcome.notify {
            screen(Event::Notice {
                tab_id: self.tab_id,
                project,
                session,
                state: status.state().label(),
            });
        }
    }

    /// プロジェクトとセッションの名前。閉じた後と、開き直した後の古い CLI では `None`。
    fn names(&self) -> Option<(String, String)> {
        let data = self.sessions.data();
        let live = data.live.get(&self.tab_id)?;
        if !Arc::ptr_eq(live, &self.live) {
            return None;
        }
        let (project, session) = data.find(self.tab_id)?;
        Some((project.name.clone(), session.name.clone()))
    }
}

impl Sink for Link {
    fn notice(&self, notice: Notice) {
        self.heard.store(true, Ordering::Relaxed);
        self.update(|status| status.on_notice(notice));
        if notice == Notice::State(Reported::Done) {
            self.sessions.follow();
        }
    }

    fn output(&self, bytes: &[u8]) {
        self.live.flow.push(bytes);
    }

    fn exited(&self, code: u32) {
        if self.start_again(code) {
            return;
        }
        self.live.flow.finish();
        self.update(|status| status.on_exit(code));
    }
}

impl Opened {
    /// 分岐の確認が必要で、まだ開始していない。
    fn elsewhere() -> Self {
        Self {
            result: OpenResult::OpenElsewhere,
            mode: None,
            notice: None,
            tab_id: None,
            name: None,
            state: None,
            reason: None,
        }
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
            startup: Mutex::default(),
            opening: RwLock::default(),
            asking: Mutex::default(),
            follow: Mutex::default(),
        }))
    }

    fn data(&self) -> MutexGuard<'_, Data> {
        self.0.data.lock().unwrap()
    }

    /// 保存データの読み取り。画面の表示のたびに呼ばれる。
    ///
    /// 画面が再読み込みされたときは、前の画面の CLI を止めてから返す。残すと、同じ会話が
    /// 「ほかのターミナルで開いている」と判定され、分岐して二重に動く。
    pub fn load(&self) -> Workspace {
        let _opening = self.0.opening.write().unwrap();
        let reloaded = !self.data().live.is_empty();
        let (result, broken_file, read) = if reloaded {
            self.stop_all();
            // 保存に失敗していても失わないように、ファイルではなく手元の内容を使う
            (LoadResult::Ok, None, self.data().settings.clone())
        } else {
            match self.0.store.load() {
                Loaded::Ok(settings) => (LoadResult::Ok, None, settings),
                Loaded::None => (LoadResult::None, None, Settings::default()),
                Loaded::Broken(name) => (LoadResult::Broken, name, Settings::default()),
            }
        };
        // 復元のときに、動作中の一覧を確認し直す
        *self.0.startup.lock().unwrap() = None;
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
        let _opening = self.0.opening.read().unwrap();
        let folder = request.project_path;
        folder::check(&folder)?;
        let claude = (self.0.place.claude)().ok_or(Error::CliNotFound)?;
        let id = Uuid::new_v4().to_string();
        let opening = Opening {
            tab_id: self.data().reserve_tab(),
            supported: claude::supports_status(claude.version()),
            claude,
            start: Start::New { id: id.clone() },
            folder: folder.clone(),
            size: Size {
                cols: request.cols,
                rows: request.rows,
            },
            retry_new: false,
        };
        let started = self.launch(opening, output, |data, tab_id| {
            data.add_session(tab_id, id, &folder, None, None)
        })?;
        self.save();
        Ok(started)
    }

    /// 保存したセッションの再開。決め方は詳細設計書 4.5 の表のとおり。
    pub fn open(&self, request: OpenSavedSession, output: Output) -> Result<Opened, Error> {
        let _opening = self.0.opening.read().unwrap();
        let source = match request.source {
            contract::Source::Restore => Source::Restore,
            contract::Source::Closed => Source::Closed,
            contract::Source::History => Source::History,
            contract::Source::Ended => Source::Ended,
        };
        let saved = self.data().saved(source, &request.target_id);
        let saved = saved.ok_or(Error::RecordMissing)?;
        folder::check(&saved.folder)?;
        let claude = (self.0.place.claude)().ok_or(Error::CliNotFound)?;
        let ask = || {
            let supported = claude::supports_status(claude.version());
            (supported, claude.agents().unwrap_or_default())
        };
        let (supported, agents) = if source == Source::Restore {
            let mut startup = self.0.startup.lock().unwrap();
            startup.get_or_insert_with(ask).clone()
        } else {
            ask()
        };
        let situation = Situation {
            open_elsewhere: agents.iter().any(|agent| agent.id == saved.id),
            record: record::find(&self.0.place.records, &saved.id),
            has_conversation: saved.has_conversation,
        };

        let new_id = || Uuid::new_v4().to_string();
        let mut name = saved.name.clone();
        let mut has_conversation = false;
        let mut notice = None;
        let mut retry_new = false;
        let (mode, start) = match resume::decide(source, situation, request.allow_fork) {
            Decision::Ask => return Ok(Opened::elsewhere()),
            Decision::Gone => {
                self.data().remove_closed(&saved.id);
                self.save();
                return Err(Error::RecordMissing);
            }
            Decision::Fork => {
                name = saved.name.as_deref().map(resume::fork_name);
                let (from, id) = (saved.id.clone(), new_id());
                (Mode::Forked, Start::Fork { from, id })
            }
            Decision::Resume { retry_new: retry } => {
                retry_new = retry;
                has_conversation = saved.has_conversation || situation.record == Record::Found;
                let id = saved.id.clone();
                (Mode::Resumed, Start::Resume { id })
            }
            Decision::New { notice: missing } => {
                notice = missing.then_some(OpenNotice::RecordMissing);
                (Mode::New, Start::New { id: new_id() })
            }
        };

        let tab_id = match request.target_id {
            Target::Tab(tab_id) => {
                // 終了した CLI の後始末。動作中のものが残っていれば止める
                self.stop(tab_id);
                tab_id
            }
            Target::Conversation(_) => self.data().reserve_tab(),
        };
        let id = start.id().to_owned();
        let opening = Opening {
            tab_id,
            claude,
            supported,
            start,
            folder: saved.folder.clone(),
            size: Size {
                cols: request.cols,
                rows: request.rows,
            },
            retry_new,
        };
        let started = self.launch(opening, output, |data, tab_id| {
            if !source.is_listed() {
                data.replace(tab_id, id, name.as_deref(), has_conversation);
                return name.unwrap_or_default();
            }
            if mode == Mode::Resumed {
                data.remove_closed(&id);
            }
            let name = data.add_session(tab_id, id.clone(), &saved.folder, name, saved.project);
            data.replace(tab_id, id, None, has_conversation);
            name
        })?;
        self.save();
        Ok(Opened {
            result: OpenResult::Started,
            mode: Some(mode),
            notice,
            tab_id: Some(started.tab_id),
            name: Some(started.name),
            state: Some(started.state),
            reason: started.reason,
        })
    }

    /// CLI を起動し、成功したときだけ `register` で保存データに反映する。`register` は名前を返す。
    fn launch(
        &self,
        opening: Opening,
        mut output: Output,
        register: impl FnOnce(&mut Data, u32) -> String,
    ) -> Result<Started, Error> {
        let tab_id = opening.tab_id;
        let live = Arc::new(Live {
            flow: Flow::new(),
            running: Mutex::new(Running {
                status: Status::start(opening.supported),
                pty: None,
                size: opening.size,
            }),
        });
        // 反映が終わるまで、CLI からの知らせの処理を待たせる
        let mut running = live.running.lock().unwrap();
        self.spawn(opening, &live, &mut running)?;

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

    /// 擬似端末で CLI を起動し、状態を開始の直後に戻す。
    fn spawn(
        &self,
        opening: Opening,
        live: &Arc<Live>,
        running: &mut Running,
    ) -> Result<(), Error> {
        let launch = Launch {
            program: opening.claude.program.clone(),
            args: opening.start.args(),
            folder: opening.folder.clone(),
            env: opening.claude.env.clone(),
            size: opening.size,
            notice_limit: NOTICE_LIMIT,
        };
        let supported = opening.supported;
        let link = Arc::new(Link {
            sessions: self.clone(),
            tab_id: opening.tab_id,
            live: live.clone(),
            heard: AtomicBool::new(false),
            started: Instant::now(),
            retry: Mutex::new(opening.retry_new.then_some(opening)),
        });
        let pty = Pty::spawn(launch, link.clone()).map_err(|_| Error::SpawnFailed)?;
        running.pty = Some(Arc::new(pty));
        running.status = Status::start(supported);
        let wait = self.0.place.query_wait;
        thread::spawn(move || {
            thread::sleep(wait);
            if !link.heard.load(Ordering::Relaxed) {
                link.update(Status::on_timeout);
            }
        });
        Ok(())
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
        if let Some(live) = self.live(tab_id) {
            live.running.lock().unwrap().size = size;
        }
        if let Some(pty) = self.pty(tab_id) {
            // 直前に終了したときだけ失敗する
            let _ = pty.resize(size);
        }
    }

    /// 会話の番号を、別のスレッドで確認する。待つ間に来た依頼は、次の1回にまとめる。
    fn follow(&self) {
        let mut follow = self.0.follow.lock().unwrap();
        follow.again = true;
        if follow.running {
            return;
        }
        follow.running = true;
        let sessions = self.clone();
        thread::spawn(move || loop {
            {
                let mut follow = sessions.0.follow.lock().unwrap();
                if !follow.again {
                    follow.running = false;
                    return;
                }
                follow.again = false;
            }
            if sessions.refresh() {
                sessions.save();
            }
        });
    }

    /// 動作中のセッションの、会話の番号と会話の有無を最新にする。変わったときは true。
    fn refresh(&self) -> bool {
        let _one = self.0.asking.lock().unwrap();
        let live: Vec<_> = {
            let data = self.data();
            let list = data.live.iter();
            list.map(|(tab, live)| (*tab, live.clone())).collect()
        };
        let alive = live.into_iter().filter_map(|(tab_id, live)| {
            let running = live.running.lock().unwrap();
            let pid = running.pty.as_ref()?.pid()?;
            running.status.alive().then_some((tab_id, pid))
        });
        let alive: Vec<_> = alive.collect();
        if alive.is_empty() {
            return false;
        }
        // 一覧を使えないときは、番号をそのままにして、会話の有無だけを確認する
        let claude = (self.0.place.claude)();
        let agents = claude
            .and_then(|claude| claude.agents())
            .unwrap_or_default();
        let mut changed = false;
        for (tab_id, pid) in alive {
            let found = agents.iter().find(|agent| agent.pid == pid);
            changed |= self.follow_one(tab_id, found.map(|agent| agent.id.as_str()));
        }
        changed
    }

    fn follow_one(&self, tab_id: u32, found: Option<&str>) -> bool {
        let Some(now) = self.data().tabs.get(&tab_id).cloned() else {
            return false;
        };
        let usable = |id: &&str| id.len() == 36 && Uuid::try_parse(id).is_ok();
        let id = found.filter(usable).unwrap_or(&now).to_owned();
        let recorded = record::find(&self.0.place.records, &id) == Record::Found;
        let mut data = self.data();
        // 確認の間に閉じたか番号が変わったとき、ほかのタブと同じ会話になるときは、変えない
        if data.tabs.get(&tab_id) != Some(&now) || data.tab_of(&id).is_some_and(|t| t != tab_id) {
            return false;
        }
        let Some((_, session)) = data.find(tab_id) else {
            return false;
        };
        let has_conversation = recorded || (id == now && session.has_conversation);
        if id == now && has_conversation == session.has_conversation {
            return false;
        }
        data.replace(tab_id, id, None, has_conversation);
        true
    }

    /// セッションを閉じる。会話の番号の確認、保存、CLI の停止の順に行う。
    pub fn close(&self, tab_id: u32) -> Closed {
        if let Some(live) = self.live(tab_id) {
            live.running.lock().unwrap().status.on_closing();
        }
        self.refresh();
        // CLI の終了後は、会話の有無だけを確認する
        self.follow_one(tab_id, None);
        let listed = self.data().close(tab_id);
        // 保存に失敗しても、画面に知らせて停止まで進む
        self.save();
        self.stop(tab_id);
        Closed { listed }
    }

    /// アプリの終了の準備。すべてのセッションの番号を確認し、保存してから停止する。
    pub fn exit(&self) {
        let live: Vec<_> = self.data().live.clone().into_iter().collect();
        for (_, live) in &live {
            live.running.lock().unwrap().status.on_closing();
        }
        self.refresh();
        self.save();
        for (tab_id, _) in live {
            self.stop(tab_id);
        }
    }

    /// すべてのセッションの番号を確認し、保存して停止した後、CLI の終了を待つ。
    fn stop_all(&self) {
        let live = self.data().live.clone();
        let pids = live.values().filter_map(|live| {
            let running = live.running.lock().unwrap();
            let alive = running.status.alive();
            running.pty.as_ref().filter(|_| alive)?.pid()
        });
        // 止める前に開いておき、番号の使い回しで別のプログラムを待つことを防ぐ
        let handles: Vec<_> = pids
            .filter_map(|pid| unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }.ok())
            .collect();
        self.exit();
        for handle in handles {
            unsafe {
                WaitForSingleObject(handle, STOP_WAIT);
                let _ = CloseHandle(handle);
            }
        }
    }

    /// 閉じたセッションの一覧。新しい順で、30日を過ぎたものは消す。
    pub fn closed_sessions(&self) -> Vec<ClosedSession> {
        let mut data = self.data();
        let rows = &mut data.settings.closed_sessions;
        let before = rows.len();
        model::expire(rows, OffsetDateTime::now_utc());
        let items = rows.clone();
        drop(data);
        if items.len() != before {
            self.save();
        }
        items
    }

    /// フォルダの履歴。このアプリで開いている会話は除く。
    pub fn history(&self, folder: &Path) -> Vec<HistoryItem> {
        let mut found = record::history(&self.0.place.records, folder);
        let mut data = self.data();
        let projects = data.settings.projects.iter();
        let open: Vec<_> = projects.flat_map(|project| &project.sessions).collect();
        found.retain(|item| !open.iter().any(|s| s.conversation_id == item.id));
        let closed = &data.settings.closed_sessions;
        let items = found.into_iter().map(|item| {
            // このアプリで閉じた会話は、このアプリでの名前で表示する
            let row = closed.iter().find(|row| row.conversation_id == item.id);
            let name = row.map(|row| row.name.clone()).or(item.name);
            HistoryItem {
                conversation_id: item.id,
                last_prompt: item.last_prompt.filter(|_| name.is_none()),
                name,
                last_used: item.last_used.format(&Rfc3339).unwrap_or_default(),
            }
        });
        let items: Vec<_> = items.collect();
        for item in &items {
            let about = (folder.to_owned(), item.name.clone());
            data.shown.insert(item.conversation_id.clone(), about);
        }
        items
    }

    /// 開いているプロジェクトのフォルダかどうか。
    pub fn has_project(&self, folder: &Path) -> bool {
        let data = self.data();
        let mut projects = data.settings.projects.iter();
        projects.any(|project| model::same_folder(&project.path, folder))
    }

    /// CLI を停止し、管理から外す。この後は、画面にも Windows にも知らせない。
    pub fn stop(&self, tab_id: u32) {
        let Some(live) = self.data().live.remove(&tab_id) else {
            return;
        };
        let pty = {
            let mut running = live.running.lock().unwrap();
            running.status.on_closing();
            running.pty.take()
        };
        // 表示の完了が届かなくても、CLI の終了を受け取れるようにする
        live.flow.discard();
        if let Some(pty) = pty {
            pty.kill();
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
    fn add_session(
        &mut self,
        tab_id: u32,
        id: String,
        folder: &Path,
        name: Option<String>,
        project: Option<String>,
    ) -> String {
        self.tabs.insert(tab_id, id.clone());
        let projects = &mut self.settings.projects;
        let at = projects
            .iter()
            .position(|project| model::same_folder(&project.path, folder));
        let at = at.unwrap_or_else(|| {
            projects.push(Project {
                path: folder.into(),
                name: project.unwrap_or_else(|| model::project_name(folder)),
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
        let next = || model::next_session_name(sessions.iter().map(|s| s.name.as_str()));
        let name = name.unwrap_or_else(next);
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

    /// 会話の番号を、セッションの行と分割の配置で同時に書き換える。
    fn replace(&mut self, tab_id: u32, id: String, name: Option<&str>, has_conversation: bool) {
        let Some(old) = self.tabs.insert(tab_id, id.clone()) else {
            return;
        };
        for project in &mut self.settings.projects {
            if !model::replace_id(project, &old, &id) {
                continue;
            }
            for session in &mut project.sessions {
                if session.conversation_id == id {
                    session.has_conversation = has_conversation;
                    if let Some(name) = name {
                        session.name = name.to_owned();
                    }
                }
            }
        }
    }

    /// セッションを消し、会話があるときは閉じたセッションの一覧に加える。加えたときは true。
    fn close(&mut self, tab_id: u32) -> bool {
        let Some((project, session)) = self.find(tab_id) else {
            return false;
        };
        let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
        let row = ClosedSession {
            conversation_id: session.conversation_id.clone(),
            name: session.name.clone(),
            project_name: project.name.clone(),
            project_path: project.path.clone(),
            closed_at: model::timestamp(now),
        };
        let listed = session.has_conversation;
        for project in &mut self.settings.projects {
            let sessions = &mut project.sessions;
            sessions.retain(|session| session.conversation_id != row.conversation_id);
        }
        self.tabs.remove(&tab_id);
        if listed {
            self.remove_closed(&row.conversation_id);
            self.settings.closed_sessions.push(row);
        }
        model::repair(&mut self.settings);
        listed
    }

    fn remove_closed(&mut self, id: &str) {
        let rows = &mut self.settings.closed_sessions;
        rows.retain(|row| row.conversation_id != id);
    }

    fn saved(&self, source: Source, target: &Target) -> Option<Saved> {
        match (source, target) {
            (Source::Closed, Target::Conversation(id)) => {
                let mut rows = self.settings.closed_sessions.iter();
                let row = rows.find(|row| row.conversation_id == *id)?;
                Some(Saved {
                    id: id.clone(),
                    name: Some(row.name.clone()),
                    has_conversation: true,
                    folder: row.project_path.clone(),
                    project: Some(row.project_name.clone()),
                })
            }
            (Source::History, Target::Conversation(id)) => {
                let (folder, name) = self.shown.get(id)?.clone();
                Some(Saved {
                    id: id.clone(),
                    name,
                    has_conversation: true,
                    folder,
                    project: None,
                })
            }
            (Source::Restore | Source::Ended, Target::Tab(tab_id)) => {
                let (project, session) = self.find(*tab_id)?;
                Some(Saved {
                    id: session.conversation_id.clone(),
                    name: Some(session.name.clone()),
                    has_conversation: session.has_conversation,
                    folder: project.path.clone(),
                    project: None,
                })
            }
            _ => None,
        }
    }

    fn find(&self, tab_id: u32) -> Option<(&Project, &Session)> {
        let id = self.tabs.get(&tab_id)?;
        self.settings.projects.iter().find_map(|project| {
            let mut sessions = project.sessions.iter();
            let session = sessions.find(|session| session.conversation_id == *id)?;
            Some((project, session))
        })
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
