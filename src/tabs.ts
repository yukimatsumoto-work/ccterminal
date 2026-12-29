// 2段のタブ。上段はプロジェクト、下段は選択中のプロジェクトのセッション。
import { el, icon, mark } from "./frame";
import type { State } from "./ipc";
import type { Workspace } from "./workspace";

interface Item {
  /** 並べ替えても変わらない目印。 */
  key: unknown;
  name: string;
  state: State;
  selected: boolean;
}

interface RowActions {
  select(at: number): void;
  rename(at: number, name: string): void;
  move(from: number, to: number): void;
  close?(at: number): void;
}

interface Tab {
  element: HTMLElement;
  state: State | null;
  shown: Item;
}

/** 1段分のタブ。操作の途中で消えないように、同じタブの部品を使い続ける。 */
class Row {
  private tabs: Tab[] = [];
  private dragged: Tab | null = null;

  constructor(
    private readonly host: HTMLElement,
    private readonly className: string,
    private readonly actions: RowActions,
  ) {}

  render(items: Item[]): void {
    this.tabs = items.map((item) => {
      const tab = this.tabs.find(({ shown }) => shown.key === item.key) ?? this.create(item);
      this.update(tab, item);
      return tab;
    });
    const elements = this.tabs.map(({ element }) => element);
    const same = elements.length === this.host.children.length && elements.every((e, at) => e === this.host.children[at]);
    if (!same) this.host.replaceChildren(...elements);
  }

  /** 名前の変更を始める。位置を省略したときは、選択中のタブ。 */
  rename(at = this.tabs.findIndex(({ shown }) => shown.selected)): void {
    const tab = this.tabs[at];
    const label = tab?.element.querySelector(".n");
    if (!tab || !label) return;
    const input = el("input", { "aria-label": "新しい名前" });
    input.value = tab.shown.name;
    tab.element.draggable = false;
    label.replaceWith(input);
    input.focus();
    input.select();
    let finished = false;
    const finish = (accepted: boolean) => {
      if (finished) return;
      finished = true;
      tab.element.draggable = true;
      input.replaceWith(el("span", { class: "n" }, tab.shown.name));
      if (accepted) this.actions.rename(this.tabs.indexOf(tab), input.value);
    };
    input.addEventListener("blur", () => finish(true));
    input.addEventListener("keydown", (event) => {
      event.stopPropagation();
      // 日本語の変換を確定する Enter では、終わらない
      if (event.isComposing) return;
      if (event.key === "Enter") finish(true);
      if (event.key === "Escape") finish(false);
    });
  }

  private create(item: Item): Tab {
    const element = el(
      "div",
      { class: `tab ${this.className}`, role: "tab", tabindex: "0", draggable: "true" },
      el("span", { class: "n" }),
    );
    element.title = "ダブルクリックか F2 で名前変更";
    const tab: Tab = { element, state: null, shown: item };
    const at = () => this.tabs.indexOf(tab);
    const { close } = this.actions;
    if (close) {
      const button = el("button", { class: "x", title: "セッション終了" }, icon("close"));
      button.addEventListener("click", () => close(at()));
      element.append(button);
    }
    const inside = (event: Event) => (event.target as Element).closest("button, input") !== null;
    element.addEventListener("click", (event) => {
      if (!inside(event)) this.actions.select(at());
    });
    element.addEventListener("dblclick", (event) => {
      if (!inside(event)) this.rename(at());
    });
    element.addEventListener("keydown", (event) => {
      if (inside(event) || (event.key !== "Enter" && event.key !== " ")) return;
      event.preventDefault();
      this.actions.select(at());
    });

    const drop = (over: boolean) => element.classList.toggle("drop", over);
    element.addEventListener("dragstart", (event) => {
      this.dragged = tab;
      event.dataTransfer?.setData("text/plain", "");
      if (event.dataTransfer) event.dataTransfer.effectAllowed = "move";
    });
    // ほかの段から来たタブは、受け取らない
    element.addEventListener("dragover", (event) => {
      if (!this.dragged) return;
      event.preventDefault();
      drop(true);
    });
    element.addEventListener("dragleave", () => drop(false));
    element.addEventListener("drop", (event) => {
      drop(false);
      if (!this.dragged) return;
      event.preventDefault();
      const from = this.tabs.indexOf(this.dragged);
      this.dragged = null;
      if (from !== at()) this.actions.move(from, at());
    });
    element.addEventListener("dragend", () => {
      this.dragged = null;
    });
    return tab;
  }

  private update(tab: Tab, item: Item): void {
    const { element } = tab;
    if (tab.state !== item.state) {
      element.querySelector(".mark")?.remove();
      element.prepend(mark(item.state));
      tab.state = item.state;
    }
    element.setAttribute("aria-selected", String(item.selected));
    const label = element.querySelector(".n");
    if (label && label.textContent !== item.name) label.textContent = item.name;
    element.querySelector(".x")?.setAttribute("aria-label", `${item.name}の終了`);
    const appeared = item.selected && !tab.shown.selected;
    tab.shown = item;
    if (appeared) element.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }
}

export interface TabActions {
  /** 表示か名前か並び順が変わった。 */
  changed(): void;
  /** タブを選択した。続けて入力できるように、ターミナルを操作の対象にする。 */
  selected(): void;
  close(tab: number): void;
}

export class Tabs {
  private readonly projects: Row;
  private readonly sessions: Row;

  constructor(
    private readonly hosts: { projects: HTMLElement; sessions: HTMLElement },
    private readonly workspace: Workspace,
    actions: TabActions,
  ) {
    const session = (at: number) => workspace.project?.sessions[at];
    const select = (change: () => void) => {
      change();
      actions.changed();
      actions.selected();
    };
    this.projects = new Row(hosts.projects, "ptab", {
      select: (at) => select(() => workspace.selectProject(at)),
      rename: (at, name) => {
        const target = workspace.projects[at];
        if (target && workspace.rename(target, name)) actions.changed();
      },
      move: (from, to) => {
        workspace.moveProject(from, to);
        actions.changed();
      },
    });
    this.sessions = new Row(hosts.sessions, "stab", {
      select: (at) => select(() => workspace.selectSession(session(at)?.tab_id ?? 0)),
      rename: (at, name) => {
        const target = session(at);
        if (target && workspace.rename(target, name)) actions.changed();
      },
      move: (from, to) => {
        workspace.moveSession(from, to);
        actions.changed();
      },
      close: (at) => {
        const target = session(at);
        if (target) actions.close(target.tab_id);
      },
    });
  }

  render(): void {
    const { workspace } = this;
    this.projects.render(
      workspace.projects.map((project) => ({
        key: project,
        name: project.name,
        state: workspace.projectState(project),
        selected: project === workspace.project,
      })),
    );
    this.sessions.render(
      (workspace.project?.sessions ?? []).map(({ tab_id, name }) => ({
        key: tab_id,
        name,
        state: workspace.status(tab_id).state,
        selected: tab_id === workspace.session?.tab_id,
      })),
    );
  }

  /** F2 での名前の変更。上段のタブの操作中はプロジェクト、それ以外は操作中のセッションが対象。 */
  rename(): void {
    const at = [...this.hosts.projects.children].indexOf(document.activeElement!);
    if (at >= 0) this.projects.rename(at);
    else this.sessions.rename();
  }
}
