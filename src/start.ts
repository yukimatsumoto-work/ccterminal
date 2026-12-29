// セッション開始画面。フォルダの選択と、閉じたセッションとフォルダの履歴からの再開。
import { ask } from "./dialogs";
import { el, icon } from "./frame";
import * as ipc from "./ipc";
import type { ErrorKind, HistoryItem } from "./ipc";
import type { Panes } from "./panes";
import { closedAt, forkText, START } from "./text";
import type { Workspace } from "./workspace";

const GUIDE = "選択すると、会話の続きから再開します。一覧に残る期間は、閉じてから30日です。";
const HISTORY_GUIDE = "選択すると、会話の続きから再開します。ほかのターミナルでの会話も表示します。";

/** 開始できなかった理由の案内。 */
function startMessage(kind: ErrorKind | null): string {
  switch (kind) {
    case "folder_not_found":
    case "folder_denied":
    case "cli_not_found":
      return START[kind];
    default:
      return START.spawn_failed;
  }
}

export interface StartActions {
  /** セッションを開始した。メイン画面に表示する。 */
  opened(): void;
  /** 何も開始せずに、メイン画面へ戻る。 */
  cancel(): void;
  /** 進行中のセッションの終了が済むまで待つ。その前は、閉じたセッションが一覧にない。 */
  closed(): Promise<unknown>;
}

/** 一覧から再開する会話。 */
interface Listed {
  source: "closed" | "history";
  id: string;
  /** 名前のない会話は null。 */
  name: string | null;
  path: string;
  project?: string;
}

export class StartScreen {
  private readonly path = el("output", { "aria-labelledby": "start-folder" });
  private readonly message = el("div", { role: "status" });
  private readonly choose = el("button", { class: "btn big" }, icon("folder"), "フォルダ選択");
  private readonly cancel = el("button", { class: "btn big plain" }, "取り消し");
  private readonly begin = el("button", { class: "btn big primary" }, "開始");
  private readonly guide = el("div", { role: "status" });
  private readonly heading = el("h2", { id: "start-closed" });
  private readonly columns = el("div");
  private readonly list = el("div", { class: "clist", role: "group", "aria-labelledby": "start-closed" });

  /** 確認済みの作業フォルダ。 */
  private folder: string | null = null;
  private busy = false;
  /** 表示の回数。前の表示で始めた確認の結果を、次の表示に出さないため。 */
  private visit = 0;
  /** 一覧の読み取りの回数。遅れて届いた前の結果を、後の一覧に出さないため。 */
  private reading = 0;

  constructor(
    host: HTMLElement,
    private readonly workspace: Workspace,
    private readonly panes: Panes,
    private readonly actions: StartActions,
  ) {
    const field = el(
      "div",
      { class: "field" },
      el("span", { class: "l", id: "start-folder" }, "作業フォルダ"),
      el("div", { class: "pick" }, this.path, this.choose),
      this.message,
    );
    const form = el(
      "div",
      { class: "form" },
      el("h1", {}, "セッション開始"),
      el("p", {}, "選択したフォルダで Claude Code を開始します。"),
      field,
      el("div", { class: "go" }, this.cancel, this.begin),
      this.heading,
      this.guide,
      this.columns,
      this.list,
    );
    host.replaceChildren(form);
    this.choose.addEventListener("click", () => void this.pick());
    this.cancel.addEventListener("click", actions.cancel);
    this.begin.addEventListener("click", () => void this.start());
  }

  /** 表示のたびに呼び、前の選択と案内を消す。 */
  async show(): Promise<void> {
    this.visit++;
    this.setFolder(null, "未選択");
    this.path.className = "none";
    this.say(START.folder_required);
    this.sayClosed(GUIDE);
    this.choose.focus();
    await this.refresh();
  }

  private async pick(): Promise<void> {
    const { visit } = this;
    await this.locked(async () => {
      const { path } = await ipc.pickFolder();
      if (path !== null) await this.select(path, visit);
    }, false);
  }

  /** フォルダを確認し、使えるときだけ開始できるようにする。`keepList` のときは、一覧と案内を変えない。 */
  private async select(path: string, visit: number, keepList = false): Promise<void> {
    const problem = await ipc.checkFolder(path).then(
      () => null,
      (error: unknown) => (ipc.errorKind(error) === "folder_denied" ? "folder_denied" : "folder_not_found"),
    );
    if (visit !== this.visit) return;
    this.setFolder(problem ? null : path, path);
    this.say(START[problem ?? "ready"], problem !== null);
    if (keepList) return;
    if (problem === null) void this.showHistory(path);
    else {
      this.sayClosed(GUIDE);
      await this.refresh();
    }
  }

  private async start(): Promise<void> {
    const project_path = this.folder;
    if (project_path === null) return;
    await this.locked(async () => {
      const pane = this.panes.create();
      try {
        const { tab_id, name, state, reason } = await pane.open((size, output) =>
          ipc.startSession({ project_path, ...size }, output),
        );
        this.panes.add(pane);
        this.workspace.started(tab_id, state, reason);
        this.workspace.add(project_path, { tab_id, name });
        this.actions.opened();
      } catch (error) {
        pane.dispose();
        const kind = ipc.errorKind(error);
        if (kind === "folder_not_found" || kind === "folder_denied") this.setFolder(null, project_path);
        this.say(startMessage(kind), true);
      }
    });
  }

  private async reopen(item: Listed, allow_fork = false): Promise<void> {
    const pane = this.panes.create();
    const target = { source: item.source, target_id: item.id };
    try {
      const opened = await pane.open((size, output) => ipc.openSavedSession({ ...target, allow_fork, ...size }, output));
      if (opened.result === "open_elsewhere") {
        pane.dispose();
        if (await ask(forkText(item.name), "primary")) await this.reopen(item, true);
        return;
      }
      const { tab_id, name, state, reason } = opened;
      this.panes.add(pane);
      this.workspace.started(tab_id, state, reason);
      this.workspace.add(item.path, { tab_id, name }, item.project);
      this.actions.opened();
    } catch (error) {
      pane.dispose();
      const kind = ipc.errorKind(error);
      if (kind === "record_missing" && item.source === "history") {
        await this.showHistory(item.path);
        this.sayClosed(START.historyMissing, true);
      } else if (kind === "record_missing") {
        this.sayClosed(START.recordMissing(item.name ?? ""), true);
        await this.refresh();
        await this.select(item.path, this.visit, true);
      } else if (kind === "folder_not_found") this.sayClosed(START.closedFolderMissing(item.path), true);
      else this.sayClosed(startMessage(kind), true);
    }
  }

  /** 閉じたセッションの一覧。 */
  private async refresh(): Promise<void> {
    const reading = ++this.reading;
    await this.actions.closed();
    const { items } = await ipc.listClosedSessions().catch(() => ({ items: [] }));
    if (reading !== this.reading) return;
    const rows = items.map(({ conversation_id: id, name, project_name: project, project_path: path, closed_at }) =>
      this.row([project, name], closed_at, { source: "closed", id, name, path, project }),
    );
    this.fill("閉じたセッション", ["プロジェクト", "セッション", "閉じた日時"], rows, START.empty);
  }

  /** 選んだフォルダの履歴。読み取りの間も、開始できる。 */
  private async showHistory(path: string): Promise<void> {
    const reading = ++this.reading;
    this.sayClosed(HISTORY_GUIDE);
    this.fillHistory(path, [], START.historyReading);
    await this.actions.closed();
    const found = await ipc.listHistory(path).catch(() => null);
    if (reading === this.reading) this.fillHistory(path, found?.items ?? [], START.historyEmpty);
  }

  private fillHistory(path: string, items: HistoryItem[], empty: string): void {
    const rows = items.map(({ conversation_id: id, name, last_prompt, last_used }) =>
      this.row([name ?? last_prompt ?? "―"], last_used, { source: "history", id, name, path }),
    );
    this.fill("このフォルダの履歴", ["名前", "最後に使った日時"], rows, empty);
  }

  private row(texts: string[], date: string, item: Listed): HTMLButtonElement {
    const cells = texts.map((text) => el("span", { title: text }, text));
    const row = el("button", { class: cells.length === 1 ? "cr two" : "cr" }, ...cells);
    row.append(el("span", { class: "w" }, closedAt(date)));
    row.disabled = this.busy;
    row.addEventListener("click", () => void this.locked(() => this.reopen(item)));
    return row;
  }

  private fill(title: string, columns: string[], rows: HTMLElement[], empty: string): void {
    this.heading.textContent = title;
    this.columns.className = columns.length === 2 ? "ch two" : "ch";
    this.columns.replaceChildren(...columns.map((name) => el("span", {}, name)));
    this.columns.hidden = rows.length === 0;
    this.list.replaceChildren(...(rows.length ? rows : [el("div", { class: "none-c" }, empty)]));
  }

  /** 二重の操作を防ぐ。フォルダの確認の間は、取り消しだけを使える。 */
  private async locked(run: () => Promise<void>, cancel = true): Promise<void> {
    if (this.busy) return;
    this.setBusy(true, cancel);
    try {
      await run();
    } finally {
      this.setBusy(false, true);
    }
  }

  private setBusy(busy: boolean, cancel: boolean): void {
    this.busy = busy;
    this.choose.disabled = busy;
    this.cancel.disabled = busy && cancel;
    this.begin.disabled = busy || this.folder === null;
    for (const row of this.list.querySelectorAll("button")) row.disabled = busy;
  }

  private setFolder(folder: string | null, shown: string): void {
    this.folder = folder;
    this.path.textContent = shown;
    this.path.className = folder === null ? "bad" : "";
    this.begin.disabled = this.busy || folder === null;
  }

  private say(text: string, bad = false): void {
    this.message.textContent = text;
    this.message.className = bad ? "msg bad" : "msg";
  }

  private sayClosed(text: string, bad = false): void {
    this.guide.textContent = text;
    this.guide.className = bad ? "cmsg bad" : "cmsg";
  }
}
