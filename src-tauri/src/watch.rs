//! 開いているフォルダの監視。項目の増減と名前の変更を、一定の間隔でまとめて知らせる。

use crate::folder::{self, FolderError};
use notify::event::ModifyKind;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// 知らせの間隔（詳細設計書 4.7）。変化が続く間も、この間隔で送る。
pub const INTERVAL: Duration = Duration::from_millis(300);

type Report = Arc<dyn Fn(Vec<String>) + Send + Sync>;

/// フォルダの監視。
pub struct Watch {
    report: Report,
    current: Mutex<Option<RecommendedWatcher>>,
}

impl Watch {
    /// `report` には、変化のあったフォルダの、プロジェクトからの相対パスを渡す。
    pub fn new(report: impl Fn(Vec<String>) + Send + Sync + 'static) -> Self {
        Self {
            report: Arc::new(report),
            current: Mutex::new(None),
        }
    }

    /// 監視の対象を入れ替える。空のときは監視を終える。
    pub fn set(&self, project: &Path, folders: &[String]) -> Result<(), FolderError> {
        let mut targets = Vec::new();
        for relative in folders {
            match folder::resolve(project, relative) {
                Ok(path) => targets.push((path, relative.clone())),
                Err(FolderError::Outside) => return Err(FolderError::Outside),
                // 直前に消えたものなど、監視できないフォルダは除く
                Err(_) => {}
            }
        }
        let mut current = self.current.lock().unwrap();
        // 前の監視を先に終える。まだ送っていない変化は捨てる
        *current = None;
        if targets.is_empty() {
            return Ok(());
        }
        let (sender, receiver) = mpsc::channel();
        let watcher = notify::recommended_watcher(move |event| drop(sender.send(event)));
        // 監視を始められないときは、開き直したときに最新になる
        let Ok(mut watcher) = watcher else {
            return Ok(());
        };
        for (path, _) in &targets {
            let _ = watcher.watch(path, RecursiveMode::NonRecursive);
        }
        *current = Some(watcher);
        let report = self.report.clone();
        thread::spawn(move || collect(&receiver, &targets, &report));
        Ok(())
    }
}

/// 最初の変化から一定の時間だけ集め、1回で知らせる。監視の終わりとともに終わる。
fn collect(
    events: &Receiver<notify::Result<Event>>,
    targets: &[(PathBuf, String)],
    report: &Report,
) {
    while let Ok(first) = events.recv() {
        let limit = Instant::now() + INTERVAL;
        let mut changed = folders(first, targets);
        loop {
            let left = limit.saturating_duration_since(Instant::now());
            match events.recv_timeout(left) {
                Ok(event) => changed.append(&mut folders(event, targets)),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if left.is_zero() {
                break;
            }
        }
        if !changed.is_empty() {
            report(changed.into_iter().collect());
        }
    }
}

/// 一覧の表示が変わるフォルダ。
fn folders(event: notify::Result<Event>, targets: &[(PathBuf, String)]) -> BTreeSet<String> {
    let all = || {
        targets
            .iter()
            .map(|(_, relative)| relative.clone())
            .collect()
    };
    let Ok(event) = event else {
        // 取りこぼしの可能性があるため、すべて読み直す
        return all();
    };
    if event.need_rescan() {
        return all();
    }
    // 中身だけの変更では、一覧は変わらない
    let listed = match event.kind {
        EventKind::Modify(kind) => matches!(kind, ModifyKind::Name(_)),
        EventKind::Access(_) => false,
        _ => true,
    };
    if !listed {
        return BTreeSet::new();
    }
    let has_parent = |folder: &Path| event.paths.iter().any(|path| path.parent() == Some(folder));
    let targets = targets.iter().filter(|(folder, _)| has_parent(folder));
    targets.map(|(_, relative)| relative.clone()).collect()
}
