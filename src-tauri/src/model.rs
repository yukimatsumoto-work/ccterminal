//! 保存データの決まり。名前の付け方、分割の配置の維持、閉じたセッションの消去。

use crate::store::{ClosedSession, Layout, Project, Settings};
use std::path::Path;
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime};

/// 分割の最大数（詳細設計書 4.7）。
pub const MAX_PANES: usize = 4;
/// 閉じたセッションの保存期間（詳細設計書 4.7）。
const KEEP: Duration = Duration::days(30);
const NAME: &str = "セッション ";

/// 新しいセッションの名前。同じプロジェクトの中の最大の番号に1を足す。
pub fn next_session_name<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    let last = names
        .into_iter()
        .filter_map(|name| name.strip_prefix(NAME)?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("{NAME}{}", last.saturating_add(1))
}

/// プロジェクトの名前の初期値。フォルダ名がないとき（ドライブの直下）は、パスにする。
pub fn project_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// 同じフォルダかどうか。大文字と小文字、末尾の区切りの違いは無視する。
pub fn same_folder(a: &Path, b: &Path) -> bool {
    let key = |path: &Path| {
        path.components()
            .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
    };
    key(a) == key(b)
}

/// 会話の番号を、セッションの行と分割の配置で同時に書き換える。該当がないときは false。
pub fn replace_id(project: &mut Project, old: &str, new: &str) -> bool {
    let Some(session) = project
        .sessions
        .iter_mut()
        .find(|session| session.conversation_id == old)
    else {
        return false;
    };
    session.conversation_id = new.to_owned();
    let layout = &mut project.layout;
    for id in layout.panes.iter_mut().chain([&mut layout.active]) {
        if id == old {
            *id = new.to_owned();
        }
    }
    true
}

/// 参照先のない表示、範囲外の値、空のプロジェクトを直す。
pub fn repair(settings: &mut Settings) {
    let selected = settings
        .active_project
        .and_then(|at| settings.projects.get(at))
        .map(|project| project.path.clone());
    settings
        .projects
        .retain(|project| !project.sessions.is_empty());
    for project in &mut settings.projects {
        repair_layout(project);
    }
    settings.active_project = selected
        .and_then(|path| settings.projects.iter().position(|p| p.path == path))
        .or((!settings.projects.is_empty()).then_some(0));
}

fn repair_layout(project: &mut Project) {
    let Project {
        sessions, layout, ..
    } = project;
    let mut panes: Vec<String> = Vec::new();
    for id in &layout.panes {
        let known = sessions.iter().any(|s| s.conversation_id == *id);
        if known && !panes.contains(id) && panes.len() < MAX_PANES {
            panes.push(id.clone());
        }
    }
    if panes.is_empty() {
        panes.extend(sessions.first().map(|s| s.conversation_id.clone()));
    }
    let active = if panes.contains(&layout.active) {
        layout.active.clone()
    } else {
        panes.first().cloned().unwrap_or_default()
    };
    *layout = Layout {
        panes,
        active,
        col_ratio: ratio(layout.col_ratio),
        row_ratio: ratio(layout.row_ratio),
    };
}

/// 境界の位置を、移動できる範囲（20〜80%）に収める。
pub fn ratio(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.2, 0.8)
    } else {
        0.5
    }
}

/// 閉じた日時の書式（時差つきの ISO 8601）。
pub fn timestamp(at: OffsetDateTime) -> String {
    let at = at.replace_nanosecond(0).unwrap_or(at);
    at.format(&Rfc3339).expect("日時を書式にできない")
}

/// 閉じてから30日を過ぎた行を消し、新しい順に並べる。日時を読めない行は、残して最後に置く。
pub fn expire(closed: &mut Vec<ClosedSession>, now: OffsetDateTime) {
    let at = |row: &ClosedSession| OffsetDateTime::parse(&row.closed_at, &Rfc3339).ok();
    closed.retain(|row| at(row).is_none_or(|at| now - at <= KEEP));
    closed.sort_by_key(|row| std::cmp::Reverse(at(row)));
}
