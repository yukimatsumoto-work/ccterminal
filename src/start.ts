// セッション開始画面。フォルダの選択と、閉じたセッションの再開。
import { ask } from "./dialogs";
import { el, icon } from "./frame";
import * as ipc from "./ipc";
import type { ClosedSession, ErrorKind } from "./ipc";
import type { Panes } from "./panes";
import { closedAt, forkText, START } from "./text";
import type { Workspace } from "./workspace";

const GUIDE = "選択すると、会話の続きから再開します。一覧に残る期間は、閉じてから30日です。";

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
}

export class StartScreen {
  private readonly path = el("output", { "aria-labelledby": "start-folder" });
  private readonly message = el("div", { role: "status" });
  private readonly choose = el("button", { class: "btn big" }, icon("folder"), "フォルダ選択");
  private readonly cancel = el("button", { class: "btn big plain" }, "取り消し");
  private readonly begin = el("button", { class: "btn big primary" }, "開始");
  private readonly guide = el("div", { role: "status" });
  private readonly columns: HTMLElement;
  private readonly list = el("div", { class: "clist", role: "group", "aria-labelledby": "start-closed" });

  /** 確認済みの作業フォルダ。 */
  private folder: string | null = null;
  private busy = false;
  /** 表示の回数。前の表示で始めた確認の結果を、次の表示に出さないため。 */
  private visit = 0;

  constructor(
    host: HTMLElement,
    private readonly workspace: Workspace,
    private readonly panes: Panes,
    private readonly actions: StartActions,
  ) {
    this.columns = el("div", { class: "ch" }, ...["プロジェクト", "セッション", "閉じた日時"].map((name) => el("span", {}, name)));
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
      el("h2", { id: "start-closed" }, "閉じたセッション"),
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

  /** フォルダを確認し、使えるときだけ開始できるようにする。 */
  private async select(path: string, visit: number): Promise<void> {
    const problem = await ipc.checkFolder(path).then(
      () => null,
      (error: unknown) => (ipc.errorKind(error) === "folder_denied" ? "folder_denied" : "folder_not_found"),
    );
    if (visit !== this.visit) return;
    this.setFolder(problem ? null : path, path);
    this.say(START[problem ?? "ready"], problem !== null);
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

  private async reopen(item: ClosedSession, allow_fork = false): Promise<void> {
    const pane = this.panes.create();
    const target = { source: "closed", target_id: item.conversation_id } as const;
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
      this.workspace.add(item.project_path, { tab_id, name }, item.project_name);
      this.actions.opened();
    } catch (error) {
      pane.dispose();
      const kind = ipc.errorKind(error);
      if (kind === "record_missing") {
        this.sayClosed(START.recordMissing(item.name), true);
        await this.refresh();
        await this.select(item.project_path, this.visit);
      } else if (kind === "folder_not_found") this.sayClosed(START.closedFolderMissing(item.project_path), true);
      else this.sayClosed(startMessage(kind), true);
    }
  }

  private async refresh(): Promise<void> {
    const { items } = await ipc.listClosedSessions().catch(() => ({ items: [] }));
    this.columns.hidden = items.length === 0;
    if (items.length === 0) {
      this.list.replaceChildren(el("div", { class: "none-c" }, START.empty));
      return;
    }
    const rows = items.map((item) => {
      const cells = [item.project_name, item.name].map((text) => el("span", { title: text }, text));
      const row = el("button", { class: "cr" }, ...cells, el("span", { class: "w" }, closedAt(item.closed_at)));
      row.disabled = this.busy;
      row.addEventListener("click", () => void this.locked(() => this.reopen(item)));
      return row;
    });
    this.list.replaceChildren(...rows);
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
