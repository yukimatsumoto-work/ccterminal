// 開いているプロジェクトとセッションの、並び順、分割の配置、状態。表示の部品は持たない。
import type { Layout, Project, Reason, SavedProject, Session, State } from "./ipc";

export const MAX_PANES = 4;

/** 上段のタブに表示する優先順。 */
const PRIORITY: State[] = ["error", "waiting", "running", "done", "none"];

export interface Status {
  state: State;
  reason: Reason | null;
  /** Claude Code が動作中かどうか。 */
  alive: boolean;
}

const STARTING: Status = { state: "done", reason: null, alive: true };

export function clampRatio(value: number): number {
  return Number.isFinite(value) ? Math.min(0.8, Math.max(0.2, value)) : 0.5;
}

/** 同じフォルダかどうか。大文字と小文字、区切りの違いは無視する。 */
function sameFolder(a: string, b: string): boolean {
  const key = (path: string) => path.split(/[\\/]+/).filter(Boolean).join("\\").toLowerCase();
  return key(a) === key(b);
}

function folderName(path: string): string {
  const name = path.split(/[\\/]+/).filter(Boolean).pop() ?? path;
  return name.endsWith(":") ? path : name;
}

function move<T>(list: T[], from: number, to: number): void {
  if (!(from in list) || !(to in list)) return;
  list.splice(to, 0, ...list.splice(from, 1));
}

export class Workspace {
  readonly projects: Project[];
  private selected: number;
  /** 開始の応答より先に届いた状態も残すため、知らない番号の状態も持つ。 */
  private readonly states = new Map<number, Status>();
  /** 帯を閉じたときに、受け取りなしだったセッション。 */
  private readonly dismissed = new Set<number>();

  constructor(projects: Project[] = []) {
    this.projects = projects;
    this.selected = Math.max(0, projects.findIndex((project) => project.active));
  }

  get project(): Project | undefined {
    return this.projects[this.selected];
  }

  /** 操作中のセッション。 */
  get session(): Session | undefined {
    return this.project?.sessions.find(({ tab_id }) => tab_id === this.project?.layout.active);
  }

  find(tab: number): { project: Project; session: Session } | undefined {
    for (const project of this.projects) {
      const session = project.sessions.find(({ tab_id }) => tab_id === tab);
      if (session) return { project, session };
    }
    return undefined;
  }

  // 状態

  status(tab: number): Status {
    return this.states.get(tab) ?? STARTING;
  }

  setStatus(tab: number, status: Status): void {
    this.states.set(tab, status);
    if (status.state !== "none") this.dismissed.delete(tab);
  }

  /** 開始と開き直しの前に呼び、前の状態を消す。 */
  starting(tab: number): void {
    this.states.delete(tab);
    this.dismissed.delete(tab);
  }

  /** 開始の応答の状態。応答より先に知らせが届いていたときは、新しい知らせを残す。 */
  started(tab: number, state: State, reason: Reason | null): void {
    if (!this.states.has(tab)) this.setStatus(tab, { state, reason, alive: true });
  }

  /** 中のセッションの、最も優先度の高い状態。 */
  projectState(project: Project): State {
    const states = project.sessions.map(({ tab_id }) => this.status(tab_id).state);
    return PRIORITY.find((state) => states.includes(state)) ?? "done";
  }

  counts(): Record<State, number> {
    const counts = { running: 0, waiting: 0, done: 0, error: 0, none: 0 };
    for (const { tab_id } of this.sessions()) counts[this.status(tab_id).state]++;
    return counts;
  }

  // 受け取りなしの帯

  /** 受け取りなしのセッションの、理由ごとの件数。 */
  unavailable(): Record<Reason, number> {
    const counts = { old: 0, late: 0 };
    for (const tab of this.withoutState()) counts[this.status(tab).reason ?? "late"]++;
    return counts;
  }

  /** 帯を閉じた後は、該当するセッションが増えたときだけ表示する。 */
  get bandVisible(): boolean {
    return this.withoutState().some((tab) => !this.dismissed.has(tab));
  }

  dismissBand(): void {
    for (const tab of this.withoutState()) this.dismissed.add(tab);
  }

  private withoutState(): number[] {
    return this.sessions()
      .map(({ tab_id }) => tab_id)
      .filter((tab) => this.status(tab).state === "none");
  }

  private sessions(): Session[] {
    return this.projects.flatMap((project) => project.sessions);
  }

  // タブ

  /** 同じフォルダのプロジェクトに加えて表示する。ないときは、プロジェクトを作る。 */
  add(path: string, session: Session, projectName = folderName(path)): void {
    let at = this.projects.findIndex((project) => sameFolder(project.path, path));
    if (at < 0) {
      const layout: Layout = { panes: [], active: session.tab_id, col_ratio: 0.5, row_ratio: 0.5 };
      at = this.projects.push({ path, name: projectName, active: false, sessions: [], layout }) - 1;
    }
    this.selected = at;
    const { sessions, layout } = this.projects[at]!;
    sessions.push(session);
    if (layout.panes.length < MAX_PANES) layout.panes.push(session.tab_id);
    else layout.panes[MAX_PANES - 1] = session.tab_id;
    layout.active = session.tab_id;
  }

  /** セッションを消す。最後の1つのときは、プロジェクトも消す。 */
  remove(tab: number): void {
    const project = this.find(tab)?.project;
    if (!project) return;
    this.starting(tab);
    const { sessions, layout } = project;
    sessions.splice(
      sessions.findIndex(({ tab_id }) => tab_id === tab),
      1,
    );
    const first = sessions[0];
    if (!first) {
      const at = this.projects.indexOf(project);
      this.projects.splice(at, 1);
      if (at <= this.selected) this.selected = Math.max(0, this.selected - 1);
      return;
    }
    layout.panes = layout.panes.filter((pane) => pane !== tab);
    if (layout.panes.length === 0) layout.panes = [first.tab_id];
    if (layout.active === tab) layout.active = layout.panes[0]!;
  }

  selectProject(at: number): void {
    if (at in this.projects) this.selected = at;
  }

  /** セッションを、操作中の表示領域に表示する。表示済みのときは、その領域を操作の対象にする。 */
  selectSession(tab: number): void {
    const project = this.find(tab)?.project;
    if (!project) return;
    this.selected = this.projects.indexOf(project);
    const { layout } = project;
    if (!layout.panes.includes(tab)) layout.panes[Math.max(0, layout.panes.indexOf(layout.active))] = tab;
    layout.active = tab;
  }

  /** 名前の変更。空のときは、変更前の名前のままにする。変わったときは true。 */
  rename(target: Project | Session, name: string): boolean {
    const next = name.trim();
    if (!next || next === target.name) return false;
    target.name = next;
    return true;
  }

  moveProject(from: number, to: number): void {
    const project = this.project;
    move(this.projects, from, to);
    if (project) this.selected = this.projects.indexOf(project);
  }

  /** 選択中のプロジェクトの中での並べ替え。 */
  moveSession(from: number, to: number): void {
    move(this.project?.sessions ?? [], from, to);
  }

  // 分割

  /** 分割を追加できない理由。full は4つを表示中、empty は追加できるセッションなし。 */
  get splitBlocked(): "full" | "empty" | null {
    const { layout } = this.project ?? {};
    if (layout && layout.panes.length >= MAX_PANES) return "full";
    return this.nextToSplit() ? null : "empty";
  }

  /** 表示していないセッションを、タブの並び順で1つ表示する。 */
  split(): void {
    const next = this.nextToSplit();
    if (!this.project || !next || this.splitBlocked) return;
    this.project.layout.panes.push(next.tab_id);
    this.project.layout.active = next.tab_id;
  }

  /** 表示だけを終え、セッションは残す。最後の1つは残す。 */
  unsplit(tab: number): void {
    const { layout } = this.project ?? {};
    if (!layout || layout.panes.length < 2 || !layout.panes.includes(tab)) return;
    layout.panes = layout.panes.filter((pane) => pane !== tab);
    if (layout.active === tab) layout.active = layout.panes[0]!;
  }

  private nextToSplit(): Session | undefined {
    const { sessions, layout } = this.project ?? {};
    return sessions?.find(({ tab_id }) => !layout?.panes.includes(tab_id));
  }

  setRatio(side: "col_ratio" | "row_ratio", value: number): void {
    if (this.project) this.project.layout[side] = clampRatio(value);
  }

  /** 保存する内容。 */
  saved(): SavedProject[] {
    return this.projects.map(({ name, sessions, layout }, at) => ({
      name,
      active: at === this.selected,
      sessions: sessions.map(({ tab_id, name }) => ({ tab_id, name })),
      layout: { ...layout, panes: [...layout.panes] },
    }));
  }
}
