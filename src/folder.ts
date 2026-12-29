// 選択中のプロジェクトのフォルダの一覧。
import { el } from "./frame";
import * as ipc from "./ipc";
import type { Entry, Project } from "./ipc";
import { FOLDER, PANE } from "./text";
import type { Workspace } from "./workspace";

/** プロジェクトのフォルダそのもの。 */
const ROOT = "";

const join = (folder: string, name: string) => (folder === ROOT ? name : `${folder}/${name}`);
const parent = (path: string) => path.slice(0, Math.max(0, path.lastIndexOf("/")));

/** プロジェクトごとの、開いているフォルダと選択。切り替えて戻ったときに、同じ状態で表示する。 */
interface Opened {
  folders: Set<string>;
  selected: string | null;
}

type Listed = Entry[] | "folder_not_found" | "folder_denied";

export class FolderPanel {
  private readonly root = el("span", { class: "p" });
  private readonly hidden = el("input", { type: "checkbox" });
  private readonly tree = el("div", { class: "tree", role: "tree", "aria-label": "フォルダの一覧" });

  private readonly opened = new WeakMap<Project, Opened>();
  private project: Project | undefined;
  private lists = new Map<string, Listed>();
  /** フォルダごとの取得の回数。遅れて届いた古い一覧を捨てる。 */
  private readonly requests = new Map<string, number>();
  /** 監視しているプロジェクトのフォルダと、その中のフォルダ。 */
  private watched = { path: "", key: "[]" };

  constructor(
    private readonly host: HTMLElement,
    private readonly workspace: Workspace,
  ) {
    const heading = el("h2", {}, "フォルダ");
    const label = el("label", { class: "chk" }, this.hidden, "隠しファイルの表示");
    host.replaceChildren(el("div", { class: "fh" }, heading, this.root, label), this.tree);
    this.hidden.addEventListener("change", () => void this.load(this.visible()));
    this.tree.addEventListener("click", (event) => {
      const path = (event.target as Element).closest<HTMLElement>("[data-path]")?.dataset.path;
      if (path !== undefined) void this.select(path);
    });
  }

  get shown(): boolean {
    return !this.host.hidden;
  }

  /** 一覧の表示を切り替える。閉じている間は、監視もしない。 */
  toggle(): void {
    this.host.hidden = this.shown;
    this.project = undefined;
    if (this.shown) this.render();
    else void this.watch();
  }

  /** プロジェクトの切り替えと、セッションの状態の反映。 */
  render(): void {
    if (!this.shown) return;
    const { project } = this.workspace;
    if (project === this.project) return;
    this.project = project;
    this.lists = new Map();
    this.root.textContent = project?.path ?? "";
    this.draw();
    if (project) void this.load(this.visible());
    else void this.watch();
  }

  /** 変化の知らせのあったフォルダだけを、取得し直す。 */
  async refresh(folders: string[]): Promise<void> {
    const visible = this.visible();
    await this.load(folders.filter((folder) => visible.includes(folder)));
  }

  private get state(): Opened {
    const project = this.project;
    if (!project) return { folders: new Set(), selected: null };
    const state = this.opened.get(project) ?? { folders: new Set<string>(), selected: null };
    this.opened.set(project, state);
    return state;
  }

  /** 表示している一覧のフォルダ。上のフォルダを閉じたものは除く。 */
  private visible(): string[] {
    if (!this.shown || !this.project) return [];
    const { folders } = this.state;
    const open = (path: string): boolean => path === ROOT || (folders.has(path) && open(parent(path)));
    return [ROOT, ...[...folders].filter(open)];
  }

  private async select(path: string): Promise<void> {
    const { state } = this;
    state.selected = path;
    if (this.entry(path)?.is_folder) {
      if (state.folders.delete(path)) void this.watch();
      else {
        state.folders.add(path);
        this.draw();
        // 中で開いていたフォルダも、最新にする
        const inside = (folder: string) => folder === path || folder.startsWith(`${path}/`);
        await this.load(this.visible().filter(inside));
        return;
      }
    }
    this.draw();
  }

  private entry(path: string): Entry | undefined {
    const list = this.lists.get(parent(path));
    return Array.isArray(list) ? list.find(({ name }) => join(parent(path), name) === path) : undefined;
  }

  /** 監視を始めてから取得し、その間の変化を取りこぼさない。 */
  private async load(folders: string[]): Promise<void> {
    const { project } = this;
    if (!project || folders.length === 0) return;
    await this.watch();
    const show_hidden = this.hidden.checked;
    await Promise.all(
      folders.map(async (relative_path) => {
        const request = (this.requests.get(relative_path) ?? 0) + 1;
        this.requests.set(relative_path, request);
        const list = await ipc
          .listFolder({ project_path: project.path, relative_path, show_hidden })
          .then(({ entries }): Listed => entries)
          .catch((error): Listed => (ipc.errorKind(error) === "folder_denied" ? "folder_denied" : "folder_not_found"));
        if (project === this.project && this.requests.get(relative_path) === request) this.lists.set(relative_path, list);
      }),
    );
    if (project !== this.project) return;
    this.forget();
    this.draw();
  }

  /** 消えたフォルダと項目を、開いているものと選択から外す。 */
  private forget(): void {
    const { state } = this;
    const gone = (path: string) => Array.isArray(this.lists.get(parent(path))) && !this.entry(path);
    const before = state.folders.size;
    for (const folder of state.folders) if (gone(folder)) state.folders.delete(folder);
    if (state.selected !== null && gone(state.selected)) state.selected = null;
    if (state.folders.size !== before) void this.watch();
  }

  private async watch(): Promise<void> {
    // プロジェクトがなくなったときは、前の監視を終える
    const path = this.project?.path ?? this.watched.path;
    const folders = this.visible();
    const key = JSON.stringify(folders);
    if (path === this.watched.path && key === this.watched.key) return;
    this.watched = { path, key };
    // 監視できないときも、開き直したときに最新になる
    await ipc.watchFolders(path, folders).catch(() => {});
  }

  private draw(): void {
    const { scrollTop } = this.tree;
    const focused = this.tree.contains(document.activeElement) ? (document.activeElement as HTMLElement).dataset.path : null;
    this.tree.replaceChildren(...this.rows(ROOT, 0));
    this.tree.scrollTop = scrollTop;
    if (focused != null) this.tree.querySelector<HTMLElement>(`[data-path="${CSS.escape(focused)}"]`)?.focus();
  }

  private rows(folder: string, depth: number): HTMLElement[] {
    const list = this.lists.get(folder);
    if (!this.project || !list) return [];
    const indent = `padding-left:${8 + depth * 16}px`;
    if (!Array.isArray(list)) {
      const missing = folder === ROOT && list === "folder_not_found";
      return [el("div", { class: "why", style: indent }, missing ? PANE.folderMissing(this.project.path) : FOLDER.denied)];
    }
    const { folders, selected } = this.state;
    return list.flatMap(({ name, is_folder, hidden }) => {
      const path = join(folder, name);
      const open = is_folder && folders.has(path);
      const attributes = {
        ...{ class: hidden ? "row hid" : "row", role: "treeitem", style: indent, title: name, "data-path": path },
        ...{ "aria-level": String(depth + 1), "aria-selected": String(path === selected) },
        "aria-expanded": is_folder && String(open),
      };
      const row = el("button", attributes, el("i", { "aria-hidden": "true" }, is_folder ? (open ? "▾" : "▸") : ""), name);
      return open ? [row, ...this.rows(path, depth + 1)] : [row];
    });
  }
}
