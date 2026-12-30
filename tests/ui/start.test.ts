import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import type { ClosedSession } from "../../src/ipc";
import { Panes } from "../../src/panes";
import { StartScreen } from "../../src/start";
import { Workspace } from "../../src/workspace";

type Handler = (args: Record<string, unknown>) => unknown;

let host: HTMLElement;
let workspace: Workspace;
let screen: StartScreen;
let handlers: Record<string, Handler>;
let calls: [string, Record<string, unknown>][];
let closing: Promise<unknown>;
const actions = { opened: vi.fn(), cancel: vi.fn(), closed: () => closing };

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

const FOLDER = "C:\\work\\甲";
const fail = (kind: string) => () => {
  throw kind;
};

beforeEach(async () => {
  vi.clearAllMocks();
  closing = Promise.resolve();
  calls = [];
  handlers = {
    pick_folder: () => ({ path: FOLDER }),
    check_folder: () => null,
    list_closed_sessions: () => ({ items: [] }),
    start_session: () => ({ tab_id: 5, name: "セッション 1", state: "done", reason: null }),
  };
  mockIPC((command, args) => {
    calls.push([command, args as Record<string, unknown>]);
    return handlers[command]?.(args as Record<string, unknown>);
  });
  host = document.body.appendChild(document.createElement("div"));
  workspace = new Workspace();
  const panes = new Panes(document.body.appendChild(document.createElement("div")), workspace, {
    changed: vi.fn(),
    reopen: vi.fn(),
  });
  screen = new StartScreen(host, workspace, panes, actions);
  await screen.show();
});

afterEach(() => {
  clearMocks();
  document.body.replaceChildren();
});

const settled = () => new Promise((done) => setTimeout(done, 5));
const button = (label: string) => [...document.querySelectorAll("button")].find((b) => b.textContent!.includes(label))!;
async function press(label: string): Promise<void> {
  button(label).click();
  await settled();
}
const message = () => host.querySelector(".msg")!.textContent;
const guide = () => host.querySelector(".cmsg")!.textContent;
const folder = () => host.querySelector("output")!.textContent;
const count = (name: string) => calls.filter(([command]) => command === name).length;

test("start_messages", async () => {
  // 1. 未選択
  expect([folder(), message(), button("開始").disabled]).toEqual([
    "未選択",
    "フォルダを選択すると、開始できます。",
    true,
  ]);
  // 選択を取り消したときは、選択前のまま
  handlers.pick_folder = () => ({ path: null });
  await press("フォルダ選択");
  expect([folder(), message()]).toEqual(["未選択", "フォルダを選択すると、開始できます。"]);

  // 2・3. 選択したフォルダを使えない
  handlers.pick_folder = () => ({ path: FOLDER });
  handlers.check_folder = fail("folder_not_found");
  await press("フォルダ選択");
  expect([message(), button("開始").disabled]).toEqual([
    "フォルダが見つかりません。別のフォルダを選択してください。",
    true,
  ]);
  handlers.check_folder = fail("folder_denied");
  await press("フォルダ選択");
  expect([message(), button("開始").disabled]).toEqual([
    "フォルダを閲覧できません。別のフォルダを選択してください。",
    true,
  ]);

  handlers.check_folder = () => null;
  await press("フォルダ選択");
  expect([folder(), message(), button("開始").disabled]).toEqual([FOLDER, "開始できます。", false]);

  // 4・5. Claude Code を使えない。直した後に、同じフォルダでもう一度開始できる
  handlers.start_session = fail("cli_not_found");
  await press("開始");
  expect(message()).toBe("Claude Code が見つかりません。導入してから、もう一度開始してください。");
  handlers.start_session = fail("spawn_failed");
  await press("開始");
  expect(message()).toBe("Claude Code を起動できません。ターミナルで claude を実行し、動作を確認してください。");
  expect(button("開始").disabled).toBe(false);

  // 開始の時点でフォルダがなくなっていたとき
  handlers.start_session = fail("folder_not_found");
  await press("開始");
  expect([message(), button("開始").disabled]).toEqual([
    "フォルダが見つかりません。別のフォルダを選択してください。",
    true,
  ]);
  expect(document.querySelectorAll(".pane")).toHaveLength(0);
  expect(actions.opened).not.toHaveBeenCalled();
});

test("start_button_locked", async () => {
  await press("フォルダ選択");
  let finish: (value: unknown) => void = () => {};
  handlers.start_session = () => new Promise((done) => (finish = done));
  button("開始").click();
  button("開始").click();
  await settled();
  expect(count("start_session")).toBe(1);
  expect(["開始", "取り消し", "フォルダ選択"].map((label) => button(label).disabled)).toEqual([true, true, true]);
  finish({ tab_id: 5, name: "セッション 1", state: "none", reason: "old" });
  await settled();
  expect(actions.opened).toHaveBeenCalledTimes(1);
  expect([workspace.project!.path, workspace.session]).toEqual([FOLDER, { tab_id: 5, name: "セッション 1" }]);
  expect(workspace.status(5)).toEqual({ state: "none", reason: "old", alive: true });

  // 次に表示したときは、前の選択が残らない
  await screen.show();
  expect([folder(), button("開始").disabled, button("取り消し").disabled]).toEqual(["未選択", true, false]);
});

test("closed_session_cases", async () => {
  const closed = (name: string): ClosedSession => ({
    conversation_id: `id-${name}`,
    name,
    project_name: "受注",
    project_path: `C:\\work\\${name}`,
    closed_at: new Date(Date.now() - 2 * 3_600_000).toISOString(),
  });
  let items = [closed("開いている"), closed("記録なし"), closed("移動済み")];
  handlers.list_closed_sessions = () => ({ items });
  const started = { result: "started", notice: null, state: "done", reason: null };
  handlers.open_saved_session = ({ target_id, allow_fork }) => {
    if (target_id === "id-移動済み") throw "folder_not_found";
    if (target_id === "id-記録なし") {
      items = items.filter(({ conversation_id }) => conversation_id !== target_id);
      throw "record_missing";
    }
    if (allow_fork) return { ...started, mode: "forked", tab_id: 8, name: "開いている（分岐）" };
    return { result: "open_elsewhere", mode: null, notice: null, tab_id: null, name: null, state: null, reason: null };
  };
  await screen.show();
  const rows = () => [...host.querySelectorAll(".cr")].map((row) => row.children[1]!.textContent);
  expect(rows()).toEqual(["開いている", "記録なし", "移動済み"]);
  expect(host.querySelector(".cr .w")!.textContent).toMatch(/^2時間前（/);

  // フォルダがない会話は、一覧に残す
  await press("移動済み");
  expect(guide()).toBe("フォルダが見つからないため、再開できません：C:\\work\\移動済み");
  expect(rows()).toHaveLength(3);

  // 記録が消えた会話は、一覧から消し、同じフォルダで開始できるようにする
  await press("記録なし");
  expect(guide()).toContain("「記録なし」は会話の記録が消えているため再開できず、一覧から消去しました。");
  expect(rows()).toEqual(["開いている", "移動済み"]);
  expect([folder(), button("開始").disabled]).toEqual(["C:\\work\\記録なし", false]);

  // ほかのターミナルで開いている会話は、同意したときだけ分岐する
  await press("開いている");
  await press("取り消し"); // 開始画面の取り消しは、確認の間は無効
  const dialog = () => document.querySelector<HTMLElement>('[role="dialog"]');
  expect(actions.cancel).not.toHaveBeenCalled();
  expect(dialog()).not.toBeNull();
  dialog()!.querySelector("button")!.click();
  await settled();
  expect(actions.opened).not.toHaveBeenCalled();
  await press("開いている");
  dialog()!.querySelectorAll("button")[1]!.click();
  await settled();
  expect(actions.opened).toHaveBeenCalledTimes(1);
  expect(workspace.session).toEqual({ tab_id: 8, name: "開いている（分岐）" });
  expect(workspace.project!.name).toBe("受注");
  expect(document.querySelectorAll(".pane")).toHaveLength(1);

  items = [];
  await screen.show();
  expect(host.querySelector(".clist")!.textContent).toBe("閉じたセッションなし");
});

const item = (name: string | null, last_prompt: string | null = null) => ({
  conversation_id: `id-${name ?? last_prompt}`,
  name,
  last_prompt,
  last_used: new Date(Date.now() - 3 * 3_600_000).toISOString(),
});
const heading = () => host.querySelector("h2")!.textContent;
const names = () => [...host.querySelectorAll(".cr")].map((row) => row.children[0]!.textContent);

test("history_list", async () => {
  expect(heading()).toBe("閉じたセッション");
  const tagged = "<b>太字</b>の指示";
  handlers.list_history = () => ({ items: [item("画面修正"), item(null, tagged), item(null)] });
  await press("フォルダ選択");
  expect(calls.find(([command]) => command === "list_history")![1]).toEqual({ project_path: FOLDER });
  expect([heading(), guide()]).toEqual([
    "このフォルダの履歴",
    "選択すると、会話の続きから再開します。ほかのターミナルでの会話も表示します。",
  ]);
  expect([...host.querySelectorAll(".ch span")].map((cell) => cell.textContent)).toEqual(["名前", "最後に使った日時"]);
  // 名前、最後の指示の冒頭、どちらもないとき。タグは文字として表示する
  expect(names()).toEqual(["画面修正", tagged, "―"]);
  expect(host.querySelector(".cr b")).toBeNull();
  expect(host.querySelector(".cr .w")!.textContent).toMatch(/^3時間前（/);

  // 履歴がないときも、開始できる
  handlers.list_history = () => ({ items: [] });
  await press("フォルダ選択");
  expect(host.querySelector(".clist")!.textContent).toBe("履歴はありません");
  expect([host.querySelector<HTMLElement>(".ch")!.hidden, button("開始").disabled]).toEqual([true, false]);

  // 使えないフォルダでは、閉じたセッションの一覧に戻る。次に表示したときも同じ
  handlers.check_folder = fail("folder_denied");
  await press("フォルダ選択");
  expect([heading(), host.querySelector(".clist")!.textContent]).toEqual(["閉じたセッション", "閉じたセッションなし"]);
  handlers.check_folder = () => null;
  await press("フォルダ選択");
  await screen.show();
  expect(heading()).toBe("閉じたセッション");
});

test("history_stale_result", async () => {
  const answers: ((value: unknown) => void)[] = [];
  handlers.list_history = () => new Promise((done) => answers.push(done));
  await press("フォルダ選択");
  // 読み取りの間も、開始とフォルダの選び直しができる
  expect(host.querySelector(".clist")!.textContent).toBe("履歴の読み取り中");
  expect([button("開始").disabled, button("フォルダ選択").disabled]).toEqual([false, false]);
  handlers.pick_folder = () => ({ path: "C:\\work\\乙" });
  await press("フォルダ選択");
  answers[1]!({ items: [item("乙の会話")] });
  await settled();
  answers[0]!({ items: [item("甲の会話")] });
  await settled();
  expect([folder(), names()]).toEqual(["C:\\work\\乙", ["乙の会話"]]);

  // 閉じたセッションの一覧に戻った後に届いた結果も、表示しない
  await press("フォルダ選択");
  await screen.show();
  answers[2]!({ items: [item("乙の会話")] });
  await settled();
  expect([heading(), names()]).toEqual(["閉じたセッション", []]);
});

test("lists_wait_for_closing", async () => {
  // 終了の処理の間は、直前に閉じたセッションが、どちらの一覧にもまだない
  let finish = () => {};
  const begin = () => (closing = new Promise<void>((done) => (finish = done)));
  handlers.list_history = () => ({ items: [item("直前の会話")] });

  const before = count("list_closed_sessions");
  begin();
  void screen.show();
  await settled();
  expect(count("list_closed_sessions")).toBe(before);
  finish();
  await settled();
  expect(count("list_closed_sessions")).toBe(before + 1);

  // 待つ間も、開始はできる
  begin();
  await press("フォルダ選択");
  expect([count("list_history"), host.querySelector(".clist")!.textContent]).toEqual([0, "履歴の読み取り中"]);
  expect(button("開始").disabled).toBe(false);
  finish();
  await settled();
  expect(names()).toEqual(["直前の会話"]);
});

test("history_reopen", async () => {
  let items = [item("画面修正"), item(null, "指示の文"), item("消えた会話")];
  handlers.list_history = () => ({ items });
  const elsewhere = { mode: null, notice: null, tab_id: null, name: null, state: null, reason: null };
  handlers.open_saved_session = ({ target_id, allow_fork }) => {
    if (target_id === "id-消えた会話") {
      items = items.slice(0, 2);
      throw "record_missing";
    }
    if (target_id === "id-指示の文" && !allow_fork) return { ...elsewhere, result: "open_elsewhere" };
    const forked = target_id === "id-指示の文";
    return {
      result: "started",
      mode: forked ? "forked" : "resumed",
      notice: null,
      tab_id: forked ? 8 : 7,
      name: forked ? "セッション 2" : "画面修正",
      state: "done",
      reason: null,
    };
  };

  // 記録が消えた会話は、案内を出して一覧を更新する。開始はできる
  await press("フォルダ選択");
  await press("消えた会話");
  expect(guide()).toBe("この会話は、記録が消えているため再開できません。同じフォルダで、新しく開始できます。");
  expect(host.querySelector(".cmsg")!.className).toContain("bad");
  expect([heading(), names(), button("開始").disabled]).toEqual([
    "このフォルダの履歴",
    ["画面修正", "指示の文"],
    false,
  ]);

  // 会話の続きから再開する
  await press("画面修正");
  expect(calls.filter(([command]) => command === "open_saved_session").at(-1)![1]).toMatchObject({
    source: "history",
    target_id: "id-画面修正",
    allow_fork: false,
  });
  expect(actions.opened).toHaveBeenCalledTimes(1);
  expect([workspace.project!.path, workspace.session]).toEqual([FOLDER, { tab_id: 7, name: "画面修正" }]);

  // ほかで開いている名前のない会話は、同意したときだけ分岐する。最後の指示の文は、名前に使わない
  await press("指示の文");
  const dialog = document.querySelector<HTMLElement>('[role="dialog"]')!;
  expect(dialog.textContent).toContain("この会話は、ほかのターミナルで開いています。");
  expect(dialog.textContent).toContain("新しい名前：「セッション 2」などの連番");
  dialog.querySelectorAll("button")[1]!.click();
  await settled();
  expect(actions.opened).toHaveBeenCalledTimes(2);
  expect(workspace.session).toEqual({ tab_id: 8, name: "セッション 2" });
});
