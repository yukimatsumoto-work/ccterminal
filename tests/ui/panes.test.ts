import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import type { Project } from "../../src/ipc";
import { type Pane, Panes } from "../../src/panes";
import { Workspace } from "../../src/workspace";

let host: HTMLElement;
let workspace: Workspace;
let panes: Panes;
let commands: [string, Record<string, unknown>][];
/** 部品が見えているかどうかの知らせ。 */
let sights: { target: Element; notify: (isIntersecting: boolean) => void }[];
const actions = { changed: vi.fn(() => panes.render()), reopen: vi.fn() };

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

function show(count: number, shown: number): void {
  const sessions = Array.from({ length: count }, (_, at) => ({ tab_id: at + 1, name: `セッション ${at + 1}` }));
  const ids = sessions.slice(0, shown).map(({ tab_id }) => tab_id);
  const layout = { panes: ids, active: 1, col_ratio: 0.5, row_ratio: 0.5 };
  const project: Project = { path: "C:\\work\\甲", name: "甲", active: true, sessions, layout };
  workspace = new Workspace([project]);
  panes = new Panes(host, workspace, actions);
  for (const { tab_id } of sessions) panes.create(tab_id);
  panes.render();
}

beforeEach(() => {
  vi.clearAllMocks();
  commands = [];
  sights = [];
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      constructor(private readonly receive: (entries: { isIntersecting: boolean }[]) => void) {}
      observe(target: Element) {
        sights.push({ target, notify: (isIntersecting) => this.receive([{ isIntersecting }]) });
      }
      disconnect() {}
    },
  );
  mockIPC((command, args) => void commands.push([command, args as Record<string, unknown>]));
  host = document.body.appendChild(document.createElement("div"));
  host.getBoundingClientRect = () => ({ left: 100, top: 50, width: 1000, height: 600 }) as DOMRect;
});

afterEach(() => {
  clearMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

const visible = () =>
  [...host.querySelectorAll<HTMLElement>(".pane:not([hidden])")]
    .sort((a, b) => Number(a.style.order) - Number(b.style.order))
    .map((pane) => [pane.getAttribute("aria-label"), pane.style.gridColumn]);
const divider = (side: "v" | "h" | "c") => host.querySelector<HTMLElement>(`.div.${side}`)!;
const element = (tab: number) => panes.get(tab)!.element;
const settled = () => new Promise((done) => setTimeout(done));

function drag(target: HTMLElement, clientX: number, clientY: number): void {
  target.dispatchEvent(new PointerEvent("pointerdown", { button: 0, bubbles: true }));
  window.dispatchEvent(new PointerEvent("pointermove", { clientX, clientY }));
}
const release = () => window.dispatchEvent(new PointerEvent("pointerup"));

test("three_panes_layout", () => {
  show(4, 3);
  // 上に2つ、下に横長で1つ
  expect(visible()).toEqual([
    ["セッション 1", ""],
    ["セッション 2", ""],
    ["セッション 3", "1 / 3"],
  ]);
  expect([host.style.gridTemplateColumns, host.style.gridTemplateRows]).toEqual(["0.5fr 0.5fr", "0.5fr 0.5fr"]);
  expect([divider("v").hidden, divider("v").style.bottom, divider("h").hidden]).toEqual([false, "50%", false]);

  workspace.split();
  panes.render();
  expect(visible().map(([, column]) => column)).toEqual(["", "", "", ""]);
  expect(divider("v").style.bottom).toBe("");

  for (const tab of [4, 3, 2]) workspace.unsplit(tab);
  panes.render();
  expect(visible()).toEqual([["セッション 1", ""]]);
  expect([host.style.gridTemplateColumns, host.style.gridTemplateRows]).toEqual(["1fr", "1fr"]);
  expect([divider("v").hidden, divider("h").hidden]).toEqual([true, true]);
});

test("ratio_clamped", () => {
  show(4, 4);
  const { layout } = workspace.project!;
  drag(divider("v"), 400, 0);
  expect([layout.col_ratio, divider("v").style.left]).toEqual([0.3, "30%"]);
  // 離すまでは、保存しない
  expect(actions.changed).not.toHaveBeenCalled();
  window.dispatchEvent(new PointerEvent("pointermove", { clientX: 5000 }));
  release();
  expect([layout.col_ratio, layout.row_ratio]).toEqual([0.8, 0.5]);
  expect(actions.changed).toHaveBeenCalledTimes(1);

  drag(divider("h"), 0, -100);
  release();
  expect(layout.row_ratio).toBe(0.2);
  // 離した後の移動は、反映しない
  window.dispatchEvent(new PointerEvent("pointermove", { clientY: 350 }));
  expect(layout.row_ratio).toBe(0.2);
  expect(actions.changed).toHaveBeenCalledTimes(2);
});

test("cross_moves_both", () => {
  // 3分割（T字）と4分割（十字）の交わる点で、幅と高さを同時に変える
  for (const count of [3, 4]) {
    host.replaceChildren();
    vi.clearAllMocks();
    show(4, count);
    const { layout } = workspace.project!;
    const cross = divider("c");
    expect([cross.hidden, cross.style.left, cross.style.top]).toEqual([false, "50%", "50%"]);
    drag(cross, 400, 470);
    expect([layout.col_ratio, layout.row_ratio]).toEqual([0.3, 0.7]);
    expect([cross.style.left, cross.style.top]).toEqual(["30%", "70%"]);
    expect([divider("v").style.left, divider("h").style.top]).toEqual(["30%", "70%"]);
    expect(actions.changed).not.toHaveBeenCalled();
    window.dispatchEvent(new PointerEvent("pointermove", { clientX: 5000, clientY: -100 }));
    release();
    expect([layout.col_ratio, layout.row_ratio]).toEqual([0.8, 0.2]);
    expect(actions.changed).toHaveBeenCalledTimes(1);
  }
  // 交わる点がない2分割では、表示しない
  workspace.unsplit(4);
  workspace.unsplit(3);
  panes.render();
  expect([divider("v").hidden, divider("c").hidden]).toEqual([false, true]);
});

test("unsplit_keeps_session", async () => {
  show(2, 2);
  const pane = panes.get(1)!;
  const text = () => pane.view.terminal.buffer.active.getLine(0)?.translateToString(true);
  host.querySelector<HTMLElement>('[aria-label="セッション 1の分割解除"]')!.click();
  expect(visible()).toEqual([["セッション 2", ""]]);
  expect(workspace.project!.sessions).toHaveLength(2);
  expect(workspace.session!.tab_id).toBe(2);

  // 表示していない間も出力を受け取り、もう一度表示すると残っている
  pane.view.output(new TextEncoder().encode("作業中"));
  await vi.waitFor(() => expect(commands).toContainEqual(["ack_output", { tab_id: 1 }]));
  workspace.split();
  panes.render();
  expect([visible().length, text()]).toEqual([2, "作業中"]);
  expect(commands.map(([command]) => command)).not.toContain("close_session");
  // 1つだけのときは、解除のボタンを表示しない
  workspace.unsplit(1);
  panes.render();
  expect(element(2).querySelector<HTMLElement>(".pane-h .x")!.hidden).toBe(true);
});

test("fit_waits_until_visible", () => {
  show(2, 1);
  const [first, second] = [1, 2].map((tab) => vi.spyOn(panes.get(tab)!.view, "fit"));
  const see = (tab: number, visible: boolean) => {
    for (const { target, notify } of sights) if (element(tab).contains(target)) notify(visible);
  };
  see(1, true);
  see(2, false);
  first!.mockClear();
  workspace.split();
  panes.render();
  // 隠れていた領域は、見えたという知らせの後に合わせる
  expect([first!.mock.calls.length, second!.mock.calls.length]).toEqual([1, 0]);
  see(2, true);
  expect(second).toHaveBeenCalledTimes(1);
  panes.render();
  expect(second).toHaveBeenCalledTimes(2);
});

test("click_activates", () => {
  show(2, 2);
  element(2).dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
  expect(workspace.session!.tab_id).toBe(2);
  expect([element(1), element(2)].map((pane) => pane.classList.contains("on"))).toEqual([false, true]);
  element(2).dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
  expect(actions.changed).toHaveBeenCalledTimes(1);
});

test("ended_shows_reopen", () => {
  show(1, 1);
  const ended = element(1).querySelector<HTMLElement>(".reopen")!;
  expect(ended.hidden).toBe(true);
  workspace.setStatus(1, { state: "error", reason: null, alive: false });
  panes.render();
  expect([ended.hidden, ended.textContent]).toEqual([false, "会話の続きから再開開き直し"]);
  expect(panes.get(1)!.view.terminal.options.disableStdin).toBe(true);
  ended.querySelector("button")!.click();
  expect(actions.reopen).toHaveBeenCalledExactlyOnceWith(1);
});

test("open_waits_for_tab", async () => {
  show(1, 1);
  const pane: Pane = panes.create();
  let output: (bytes: Uint8Array) => void = () => {};
  let finish: (value: { tab_id: number }) => void = () => {};
  const opening = pane.open((_, receive) => {
    output = receive;
    return new Promise<{ tab_id: number }>((done) => (finish = done));
  });
  // 番号が決まる前の出力、入力、大きさの変化
  output(new TextEncoder().encode("準備中"));
  pane.view.input("1");
  pane.view.terminal.resize(100, 30);
  await new Promise<void>((done) => pane.view.terminal.write("", done));
  await settled();
  expect(commands).toEqual([]);

  finish({ tab_id: 7 });
  await opening;
  await settled();
  expect(commands).toEqual(
    expect.arrayContaining([
      ["ack_output", { tab_id: 7 }],
      ["write_input", { tab_id: 7, data: "1" }],
      ["resize_session", { tab_id: 7, cols: 100, rows: 30 }],
    ]),
  );
  expect(commands).toHaveLength(3);
});
