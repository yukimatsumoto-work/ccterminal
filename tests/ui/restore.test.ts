import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import type { Project } from "../../src/ipc";
import { Panes } from "../../src/panes";
import { Restorer } from "../../src/restore";
import { Workspace } from "../../src/workspace";

type Request = { source: string; target_id: number; allow_fork: boolean };

let workspace: Workspace;
let panes: Panes;
let restorer: Restorer;
let requests: Request[];
let open: (request: Request) => unknown;
const actions = { changed: vi.fn(() => panes.render()), reveal: vi.fn() };

beforeAll(() => {
  // jsdom にない機能
  window.matchMedia ??= () =>
    ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} }) as never;
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
});

function project(name: string, ids: number[]): Project {
  const sessions = ids.map((tab_id) => ({ tab_id, name: `セッション ${tab_id}` }));
  const layout = { panes: [ids[0]!], active: ids[0]!, col_ratio: 0.5, row_ratio: 0.5 };
  return { path: `C:\\work\\${name}`, name, active: name === "甲", sessions, layout };
}

const started = (tab_id: number, more = {}) => ({
  ...{ result: "started", mode: "resumed", notice: null, tab_id, name: `セッション ${tab_id}` },
  ...{ state: "done", reason: null, ...more },
});
const elsewhere = { result: "open_elsewhere", mode: null, notice: null, tab_id: null, name: null, state: null, reason: null };

beforeEach(() => {
  vi.clearAllMocks();
  requests = [];
  open = ({ target_id }) => started(target_id);
  mockIPC((command, args) => {
    if (command !== "open_saved_session") return null;
    const { source, target_id, allow_fork } = args as unknown as Request;
    requests.push({ source, target_id, allow_fork });
    return open({ source, target_id, allow_fork });
  });
  const host = document.body.appendChild(document.createElement("div"));
  workspace = new Workspace([project("甲", [1, 2]), project("乙", [3, 4])]);
  const reopen = (tab: number) => void restorer.reopen(tab);
  panes = new Panes(host, workspace, { changed: actions.changed, reopen });
  restorer = new Restorer(workspace, panes, actions);
});

afterEach(() => {
  clearMocks();
  document.body.replaceChildren();
});

const settled = () => new Promise((done) => setTimeout(done, 5));
const note = (tab: number) => {
  const element = panes.get(tab)!.element.querySelector<HTMLElement>(".note")!;
  return element.hidden ? null : element.textContent;
};
const reopenButton = (tab: number) => panes.get(tab)!.element.querySelector<HTMLButtonElement>(".reopen button")!;
const dialog = () => document.querySelector<HTMLElement>('[role="dialog"]');
const ended = (tab: number) => {
  workspace.setStatus(tab, { state: "error", reason: null, alive: false });
  panes.render();
};
const DEAD = { state: "error", reason: null, alive: false };

test("restore_continues", async () => {
  open = ({ target_id }) => {
    if (target_id === 1) throw "folder_not_found";
    if (target_id === 2) return started(2, { mode: "new", notice: "record_missing" });
    if (target_id === 3) throw "cli_not_found";
    return started(4, { mode: "forked", name: "セッション 4（分岐）", state: "none", reason: "old" });
  };
  await restorer.restore();
  // 失敗があっても、タブの並び順に最後まで進む。分岐の確認はしない
  expect(requests).toEqual([1, 2, 3, 4].map((target_id) => ({ source: "restore", target_id, allow_fork: true })));
  expect([1, 2, 3, 4].map(note)).toEqual([
    "フォルダが見つかりません：C:\\work\\甲",
    "前の会話の記録が消えているため、新しい会話として開始しました。",
    "Claude Code が見つかりません。導入してから、開き直してください。",
    null,
  ]);
  expect([1, 2, 3, 4].map((tab) => workspace.status(tab))).toEqual([
    DEAD,
    { state: "done", reason: null, alive: true },
    DEAD,
    { state: "none", reason: "old", alive: true },
  ]);
  expect(workspace.find(4)!.session.name).toBe("セッション 4（分岐）");
});

test("restore_nothing", async () => {
  // 開いているセッションがない起動では、保存しない
  workspace = new Workspace([]);
  await new Restorer(workspace, panes, actions).restore();
  expect(actions.changed).not.toHaveBeenCalled();
  expect(requests).toEqual([]);
});

test("reopen_cases", async () => {
  await restorer.restore();
  requests = [];
  // 動作中のセッションは、開き直さない
  await restorer.reopen(1);
  expect(requests).toEqual([]);

  // 会話の続きから再開。待つ間は、二重に開かない
  ended(1);
  reopenButton(1).click();
  reopenButton(1).click();
  await settled();
  expect(requests).toEqual([{ source: "ended", target_id: 1, allow_fork: false }]);
  expect(workspace.status(1).alive).toBe(true);

  // 記録が消えているときは、新しい会話で開始して案内する
  ended(1);
  open = () => started(1, { mode: "new", notice: "record_missing" });
  await restorer.reopen(1);
  expect(note(1)).toBe("前の会話の記録が消えているため、新しい会話として開始しました。");

  // ほかのターミナルで開いているときは、取り消すと終了のまま
  ended(1);
  requests = [];
  open = ({ allow_fork }) => (allow_fork ? started(1, { mode: "forked", name: "セッション 1（分岐）" }) : elsewhere);
  reopenButton(1).click();
  await settled();
  expect(dialog()!.textContent).toContain("新しい名前：セッション 1（分岐）");
  dialog()!.querySelectorAll("button")[0]!.click();
  await settled();
  expect([workspace.status(1), workspace.find(1)!.session.name]).toEqual([DEAD, "セッション 1"]);
  expect(reopenButton(1).disabled).toBe(false);

  // 同意すると、分岐して名前が変わる
  reopenButton(1).click();
  await settled();
  dialog()!.querySelectorAll("button")[1]!.click();
  await settled();
  expect(requests.map(({ allow_fork }) => allow_fork)).toEqual([false, false, true]);
  expect([workspace.status(1).alive, workspace.find(1)!.session.name]).toEqual([true, "セッション 1（分岐）"]);
});

test("reopen_folder_missing_again", async () => {
  open = () => {
    throw "folder_not_found";
  };
  await restorer.restore();
  const text = "フォルダが見つかりません：C:\\work\\甲";
  panes.get(1)!.element.querySelector<HTMLElement>('[aria-label="案内を閉じる"]')!.click();
  expect(note(1)).toBeNull();
  await restorer.reopen(1);
  expect([note(1), workspace.status(1)]).toEqual([text, DEAD]);
  // フォルダを戻すと、開き直せて案内も消える
  open = ({ target_id }) => started(target_id);
  await restorer.reopen(1);
  expect([note(1), workspace.status(1).alive]).toEqual([null, true]);
});

test("focus_session_shows", async () => {
  await restorer.restore();
  restorer.focus(4);
  expect([workspace.project!.name, workspace.session!.tab_id]).toEqual(["乙", 4]);
  expect(panes.get(4)!.element.hidden).toBe(false);
  expect(actions.reveal).toHaveBeenCalledTimes(1);
  // 閉じた後のセッションでは、表示を変えない
  workspace.remove(3);
  restorer.focus(3);
  expect(workspace.session!.tab_id).toBe(4);
  expect(actions.reveal).toHaveBeenCalledTimes(1);
});

test("closed_while_waiting", async () => {
  let finish: (value: unknown) => void = () => {};
  open = ({ target_id }) => (target_id === 1 ? new Promise((done) => (finish = done)) : started(target_id));
  const restoring = restorer.restore();
  await settled();
  // 復元を待つ間に閉じたセッションは、開かない
  workspace.remove(3);
  let ready = false;
  const waiting = restorer.settled(1).then(() => (ready = true));
  await settled();
  expect(ready).toBe(false);
  finish(started(1));
  await Promise.all([waiting, restoring]);
  expect(requests.map(({ target_id }) => target_id)).toEqual([1, 2, 4]);
});
