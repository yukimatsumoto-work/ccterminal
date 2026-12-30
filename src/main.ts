import "@xterm/xterm/css/xterm.css";
import "./styles.css";
import { Band } from "./band";
import { confirmClose, confirmExit, showBroken, showSaveFailed } from "./dialogs";
import { FolderPanel } from "./folder";
import { renderFooter } from "./footer";
import { createFrame } from "./frame";
import * as ipc from "./ipc";
import { Panes } from "./panes";
import { Restorer } from "./restore";
import { StartScreen } from "./start";
import { Tabs } from "./tabs";
import { Workspace } from "./workspace";

const SPLIT = { full: "分割は最大4つ", empty: "並べるセッションなし", ready: "別のセッションを並べて表示" };

const loaded = await ipc.loadWorkspace();
const workspace = new Workspace(loaded.projects);

const frame = createFrame(document.querySelector<HTMLElement>("#app")!, {
  exit: () => void exit(),
  add: () => {
    frame.show("start");
    void start.show();
  },
  split: () => {
    workspace.split();
    changed();
    panes.focus();
  },
  toggleFolder: () => {
    folder.toggle();
    render();
  },
});
const panes = new Panes(frame.panes, workspace, { changed, reopen: (tab) => void restorer.reopen(tab) });
const tabs = new Tabs(frame, workspace, { changed, selected: () => panes.focus(), close: (tab) => void close(tab) });
const band = new Band(frame.band, workspace);
const restorer = new Restorer(workspace, panes, { changed, reveal });
const start = new StartScreen(frame.start, workspace, panes, { opened: reveal, cancel: reveal, closed: () => closing });
const folder = new FolderPanel(frame.folder, workspace, (tab, text) => {
  panes.get(tab)?.view.input(text);
  panes.focus();
});

function render(): void {
  tabs.render();
  panes.render();
  band.render();
  folder.render();
  renderFooter(frame.footer, workspace);
  frame.setEmpty(workspace.projects.length === 0);
  const blocked = workspace.splitBlocked;
  frame.split.disabled = blocked !== null;
  frame.split.title = SPLIT[blocked ?? "ready"];
  frame.toggle.setAttribute("aria-pressed", String(folder.shown));
}

function changed(): void {
  render();
  void save();
}

/** メイン画面の表示。続けて入力できるようにする。 */
function reveal(): void {
  frame.show("main");
  changed();
  panes.focus();
}

let saving: Promise<void> | null = null;
let unsaved = false;
let failed = false;

/** 配置の保存。順番が入れ替わらないように、保存の間の変更は、終わってからまとめて保存する。 */
function save(): Promise<void> {
  unsaved = true;
  saving ??= (async () => {
    while (unsaved) {
      unsaved = false;
      const failing = await ipc.saveLayout(workspace.saved()).then(
        () => false,
        () => true,
      );
      // 続けて失敗したときは、最初の1回だけ案内する
      if (failing && !failed) void showSaveFailed();
      failed = failing;
    }
    saving = null;
  })();
  return saving;
}

/** 進行中のセッションの終了。失敗しても続ける。 */
let closing: Promise<unknown> = Promise.resolve();

async function close(tab: number): Promise<void> {
  const session = workspace.find(tab)?.session;
  if (!session || !(await confirmClose(session.name, workspace.status(tab).state))) return;
  await restorer.settled(tab);
  if (!workspace.find(tab)) return;
  workspace.remove(tab);
  changed();
  panes.focus();
  const done = ipc.closeSession(tab).catch(() => {});
  closing = Promise.all([closing, done]);
  await done;
  panes.remove(tab);
  await save();
}

let exiting = false;

async function exit(): Promise<void> {
  if (exiting || !(await confirmExit(workspace.counts()))) return;
  exiting = true;
  await save();
  await ipc.exitApp();
}

window.addEventListener(
  "keydown",
  (event) => {
    const target = event.target as Element;
    const naming = target.matches(".tab input");
    if (event.key === "F2" && !naming && !document.querySelector('[role="dialog"]') && frame.start.hidden) {
      event.preventDefault();
      event.stopPropagation();
      tabs.rename();
    }
    // 名前の変更の後は、ターミナルに戻る
    if (naming && !event.isComposing && (event.key === "Enter" || event.key === "Escape")) {
      setTimeout(() => {
        if (document.activeElement === document.body) panes.focus();
      });
    }
  },
  true,
);

await Promise.all([
  ipc.on("session_state", ({ tab_id, state, reason, alive }) => {
    workspace.setStatus(tab_id, { state, reason, alive });
    render();
  }),
  ipc.on("folder_changed", ({ folders }) => void folder.refresh(folders)),
  ipc.on("focus_session", ({ tab_id }) => restorer.focus(tab_id)),
  ipc.on("save_failed", () => void showSaveFailed()),
]);
frame.show("main");
render();
if (loaded.result === "broken") void showBroken(loaded.broken_file);
void restorer.restore();
panes.focus();
