// 画面の外枠と、ウィンドウの操作。画面の部品を作る補助もここに置く。
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { State } from "./ipc";
import { STATE } from "./text";

type Child = Node | string;

/** 画面の部品を作る。属性の false は「付けない」。 */
export function el<Name extends keyof HTMLElementTagNameMap>(
  name: Name,
  attributes: Record<string, string | boolean> = {},
  ...children: Child[]
): HTMLElementTagNameMap[Name] {
  const element = document.createElement(name);
  for (const [key, value] of Object.entries(attributes)) {
    if (value !== false) element.setAttribute(key, value === true ? "" : value);
  }
  element.append(...children);
  return element;
}

const ICONS = {
  minimize: ["12", "M1 6h10", "1"],
  maximize: ["12", "M1.5 1.5h9v9h-9z", "1"],
  exit: ["12", "M1 1l10 10M11 1L1 11", "1"],
  close: ["12", "M2 2l8 8M10 2l-8 8", "1.5"],
  hide: ["12", "M2 6h8", "1.5"],
  folder: ["16", "M1.5 3.5h4.5l1.5 2h7v7.5h-13z", "1.25"],
} as const;

export function icon(name: keyof typeof ICONS): SVGElement {
  const [size, path, width] = ICONS[name];
  const space = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(space, "svg");
  const attributes = {
    ...{ width: size, height: size, viewBox: `0 0 ${size} ${size}`, "aria-hidden": "true" },
    ...{ fill: "none", stroke: "currentColor", "stroke-width": width },
  };
  for (const [key, value] of Object.entries(attributes)) svg.setAttribute(key, value);
  svg.append(document.createElementNS(space, "path"));
  svg.firstElementChild!.setAttribute("d", path);
  return svg;
}

/** 状態の色と記号。 */
export function mark(state: State): HTMLElement {
  const { mark, label } = STATE[state];
  return el("span", { class: `mark ${state}`, role: "img", "aria-label": label, title: label }, mark);
}

export interface FrameActions {
  /** 最後の確認を含む、アプリの終了。 */
  exit(): void;
  /** セッション開始画面の表示。 */
  add(): void;
  split(): void;
  toggleFolder(): void;
}

export type Frame = ReturnType<typeof createFrame>;

/** 外枠を作る。中身は、返した場所にそれぞれの部品が表示する。 */
export function createFrame(root: HTMLElement, actions: FrameActions) {
  const current = getCurrentWindow();
  const button = (attributes: Record<string, string>, action: () => void, ...children: Child[]) => {
    const element = el("button", attributes, ...children);
    element.addEventListener("click", action);
    return element;
  };

  // 何もない場所のドラッグで、ウィンドウを移動する
  const drag = { "data-tauri-drag-region": true };
  const projects = el("div", { class: "tabs", role: "tablist", "aria-label": "プロジェクト", ...drag });
  const name = el("span", { class: "appname", ...drag }, "ccterminal");
  const controls = el(
    "div",
    { class: "wc" },
    button({ "aria-label": "最小化" }, () => void current.minimize(), icon("minimize")),
    button({ "aria-label": "最大化" }, () => void current.toggleMaximize(), icon("maximize")),
    button({ "aria-label": "アプリの終了" }, actions.exit, icon("exit")),
  );
  const top = el("header", { class: "top", ...drag }, name, projects, controls);

  const sessions = el("div", { class: "tabs", role: "tablist", "aria-label": "セッション" });
  const split = button({ class: "btn" }, actions.split, "分割追加");
  const toggle = button(
    { class: "btn", "aria-pressed": "false" },
    actions.toggleFolder,
    icon("folder"),
    "フォルダ表示",
  );
  const add = button({ class: "btn" }, actions.add, "＋ セッション追加");
  const sub = el("div", { class: "sub" }, sessions, add, el("div", { class: "right" }, split, toggle));

  const band = el("div", { class: "band", role: "status", hidden: true });
  const empty = el(
    "div",
    { class: "empty", hidden: true },
    el("span", {}, "開いているセッションなし"),
    button({ class: "btn primary big" }, actions.add, "セッション追加"),
  );
  const panes = el("div", { class: "panes" });
  const folder = el("aside", { class: "folder", "aria-label": "フォルダ表示", hidden: true });
  const work = el("div", { class: "work" }, empty, panes, folder);
  const main = el("main", { class: "screen-main" }, sub, band, work);
  const start = el("main", { class: "start", hidden: true });
  const footer = el("footer", { class: "foot" });
  root.replaceChildren(top, main, start, footer);

  // タスクバーや Alt+F4 からの終了も、同じ確認を通す
  void current.onCloseRequested((event) => {
    event.preventDefault();
    actions.exit();
  });
  blockReload();
  blockDrop();

  return {
    ...{ projects, sessions, split, toggle, band, panes, folder, start, footer },
    /** メイン画面とセッション開始画面の切り替え。 */
    show(screen: "main" | "start"): void {
      main.hidden = screen !== "main";
      start.hidden = screen !== "start";
      projects.hidden = main.hidden;
      name.hidden = !main.hidden;
    },
    /** 開いているセッションがないときの表示。 */
    setEmpty(isEmpty: boolean): void {
      empty.hidden = !isEmpty;
      panes.hidden = isEmpty;
    },
  };
}

/**
 * 画面の再読み込みを防ぐ。再読み込みすると、動作中の Claude Code の作業が止まるため。
 * ターミナルの操作中は、止めるのはブラウザの動きだけで、キーは Claude Code に届く。
 */
function blockReload(): void {
  window.addEventListener(
    "keydown",
    (event) => {
      const reload = ["F5", "BrowserRefresh"].includes(event.key) || (event.ctrlKey && event.key.toLowerCase() === "r");
      if (reload) event.preventDefault();
    },
    true,
  );
  // 標準のメニューには「最新の情報に更新」がある
  window.addEventListener("contextmenu", (event) => event.preventDefault(), true);
}

/** ファイルやリンクのドロップを防ぐ。その内容の表示に移り、作業中の画面が消えるため。 */
function blockDrop(): void {
  const refuse = (event: DragEvent) => {
    // タブの並べ替えなど、受け取る部品が処理したものは除く
    if (event.defaultPrevented) return;
    event.preventDefault();
    if (event.dataTransfer) event.dataTransfer.dropEffect = "none";
  };
  window.addEventListener("dragover", refuse);
  window.addEventListener("drop", refuse);
}
