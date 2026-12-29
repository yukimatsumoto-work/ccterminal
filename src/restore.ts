// 起動時の復元、終了したセッションの開き直し、通知からの表示。
import { ask } from "./dialogs";
import * as ipc from "./ipc";
import type { Panes } from "./panes";
import { FOLDER, forkText, PANE, START } from "./text";
import type { Workspace } from "./workspace";

export interface RestoreActions {
  /** 状態か名前が変わった。 */
  changed(): void;
  /** メイン画面を表示し、操作中のセッションに入力できるようにする。 */
  reveal(): void;
}

export class Restorer {
  /** 起動の途中のセッション。 */
  private readonly opening = new Map<number, Promise<unknown>>();

  constructor(
    private readonly workspace: Workspace,
    private readonly panes: Panes,
    private readonly actions: RestoreActions,
  ) {}

  /** 保存したセッションを、タブの並び順に再開する。1件の失敗では止まらない。 */
  async restore(): Promise<void> {
    const tabs = this.workspace.projects.flatMap(({ sessions }) => sessions.map(({ tab_id }) => tab_id));
    // 変わったものがないため、保存もしない
    if (tabs.length === 0) return;
    for (const tab of tabs) this.panes.create(tab);
    this.actions.changed();
    for (const tab of tabs) await this.once(tab, () => this.open(tab, "restore", true));
  }

  /** 終了したセッションの開き直し。ほかのターミナルで開いているときは、確認してから分岐する。 */
  async reopen(tab: number): Promise<void> {
    if (this.workspace.status(tab).alive) return;
    await this.once(tab, async () => {
      if (await this.open(tab, "ended", false)) return;
      const name = this.workspace.find(tab)?.session.name;
      if (name && (await ask(forkText(name), "primary"))) await this.open(tab, "ended", true);
    });
    if (this.workspace.session?.tab_id === tab) this.panes.focus();
  }

  /** 起動の途中のセッションは、終わるまで待つ。閉じる前に呼ぶ。 */
  async settled(tab: number): Promise<void> {
    await this.opening.get(tab);
  }

  /** 通知で選択したセッションの表示。閉じた後のときは、何もしない。 */
  focus(tab: number): void {
    if (!this.workspace.find(tab)) return;
    this.workspace.selectSession(tab);
    this.actions.changed();
    this.actions.reveal();
  }

  private async once(tab: number, run: () => Promise<unknown>): Promise<void> {
    if (this.opening.has(tab) || !this.workspace.find(tab)) return;
    const pane = this.panes.get(tab);
    pane?.setBusy(true);
    const running = run().finally(() => {
      this.opening.delete(tab);
      pane?.setBusy(false);
    });
    this.opening.set(tab, running);
    await running;
  }

  /** 会話を開く。確認が必要なときだけ false。 */
  private async open(tab: number, source: "restore" | "ended", allow_fork: boolean): Promise<boolean> {
    const found = this.workspace.find(tab);
    const pane = this.panes.get(tab);
    if (!found || !pane) return true;
    const { project, session } = found;
    const before = this.workspace.status(tab);
    this.workspace.starting(tab);
    try {
      const opened = await pane.open((size, output) =>
        ipc.openSavedSession({ source, target_id: tab, allow_fork, ...size }, output),
      );
      if (opened.result === "open_elsewhere") {
        this.workspace.setStatus(tab, before);
        return false;
      }
      this.workspace.started(tab, opened.state, opened.reason);
      // 分岐しないときは、待つ間に変えた名前を残す
      if (opened.mode === "forked") this.workspace.rename(session, opened.name);
      pane.setNote(opened.notice === "record_missing" ? PANE.recordMissing : null);
    } catch (error) {
      this.workspace.setStatus(tab, { state: "error", reason: null, alive: false });
      pane.setNote(reason(error, project.path), true);
    } finally {
      this.actions.changed();
    }
    return true;
  }
}

/** 開けなかった理由の案内。 */
function reason(error: unknown, path: string): string {
  switch (ipc.errorKind(error)) {
    case "folder_not_found":
      return PANE.folderMissing(path);
    case "folder_denied":
      return FOLDER.denied;
    case "cli_not_found":
      return PANE.cliMissing;
    default:
      return START.spawn_failed;
  }
}
