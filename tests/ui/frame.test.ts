import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { createFrame, type Frame, type FrameActions, mark } from "../../src/frame";

let commands: string[];
let actions: { [Name in keyof FrameActions]: ReturnType<typeof vi.fn<() => void>> };
let frame: Frame;

const root = document.body;
const button = (label: string) => root.querySelector<HTMLElement>(`[aria-label="${label}"]`)!;

beforeEach(async () => {
  commands = [];
  mockWindows("main");
  mockIPC((command) => void commands.push(command), { shouldMockEvents: true });
  actions = { exit: vi.fn(), add: vi.fn(), split: vi.fn(), toggleFolder: vi.fn() };
  frame = createFrame(root, actions);
  await new Promise((done) => setTimeout(done));
  commands = [];
});

afterEach(clearMocks);

test("window_buttons", async () => {
  button("最小化").click();
  button("最大化").click();
  expect(commands).toEqual(["plugin:window|minimize", "plugin:window|toggle_maximize"]);
  // 終了は、ウィンドウを直接閉じずに、確認へ進む
  button("アプリの終了").click();
  expect(actions.exit).toHaveBeenCalledTimes(1);
  await emit("tauri://close-requested");
  expect(actions.exit).toHaveBeenCalledTimes(2);
  expect(commands.filter((command) => /close|destroy/.test(command))).toEqual([]);
});

test("empty_state", () => {
  const empty = root.querySelector<HTMLElement>(".empty")!;
  frame.setEmpty(true);
  expect([empty.hidden, frame.panes.hidden]).toEqual([false, true]);
  expect(empty.textContent).toBe("開いているセッションなしセッション追加");
  empty.querySelector("button")!.click();
  expect(actions.add).toHaveBeenCalledTimes(1);
  frame.setEmpty(false);
  expect([empty.hidden, frame.panes.hidden]).toEqual([true, false]);
});

test("screens_switch", () => {
  frame.show("start");
  const hidden = () => [frame.sessions.closest("main")!.hidden, frame.projects.hidden, frame.start.hidden];
  expect(hidden()).toEqual([true, true, false]);
  frame.show("main");
  expect(hidden()).toEqual([false, false, true]);
});

test("reload_blocked", () => {
  const received = vi.fn();
  root.addEventListener("keydown", received);
  const press = (key: string, options: KeyboardEventInit = {}) =>
    root.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...options }));
  // false は、ブラウザの動きを止めたこと
  expect(press("F5")).toBe(false);
  expect(press("F5", { ctrlKey: true })).toBe(false);
  expect(press("r", { ctrlKey: true })).toBe(false);
  expect(press("R", { ctrlKey: true, shiftKey: true })).toBe(false);
  // キーそのものは、ターミナルまで届く
  expect(received).toHaveBeenCalledTimes(4);
  expect(press("r")).toBe(true);
  expect(press("c", { ctrlKey: true })).toBe(true);
  expect(root.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }))).toBe(false);
  root.removeEventListener("keydown", received);
});

test("drop_blocked", () => {
  const drag = (type: string, target: EventTarget = root) => {
    const dataTransfer = { dropEffect: "copy" };
    const event = Object.assign(new Event(type, { bubbles: true, cancelable: true }), { dataTransfer });
    return [target.dispatchEvent(event), dataTransfer.dropEffect];
  };
  // false は、ファイルの内容の表示に移る動きを止めたこと
  expect(drag("dragover")).toEqual([false, "none"]);
  expect(drag("drop")).toEqual([false, "none"]);
  // タブの並べ替えなど、受け取る部品の動きは変えない
  const receiver = root.appendChild(document.createElement("div"));
  receiver.addEventListener("dragover", (event) => event.preventDefault());
  expect(drag("dragover", receiver)).toEqual([false, "copy"]);
  receiver.remove();
});

test("mark_has_label", () => {
  const element = mark("waiting");
  expect([element.textContent, element.getAttribute("aria-label")]).toEqual(["！", "入力待ち"]);
});
