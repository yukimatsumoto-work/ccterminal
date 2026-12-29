import { beforeEach, expect, test, vi } from "vitest";
import type { Project } from "../../src/ipc";
import { Tabs } from "../../src/tabs";
import { Workspace } from "../../src/workspace";

let workspace: Workspace;
let tabs: Tabs;
let hosts: { projects: HTMLElement; sessions: HTMLElement };
const actions = { changed: vi.fn(() => tabs.render()), selected: vi.fn(), close: vi.fn() };

function project(name: string, ids: number[]): Project {
  const sessions = ids.map((tab_id) => ({ tab_id, name: `セッション ${tab_id}` }));
  const layout = { panes: [ids[0]!], active: ids[0]!, col_ratio: 0.5, row_ratio: 0.5 };
  return { path: `C:\\work\\${name}`, name, active: false, sessions, layout };
}

beforeEach(() => {
  vi.clearAllMocks();
  document.body.innerHTML = "<div></div><div></div>";
  const [projects, sessions] = document.body.children as unknown as [HTMLElement, HTMLElement];
  hosts = { projects, sessions };
  workspace = new Workspace([project("甲", [1, 2, 3]), project("乙", [4])]);
  tabs = new Tabs(hosts, workspace, actions);
  tabs.render();
});

const names = (host: HTMLElement) => [...host.querySelectorAll(".n")].map((label) => label.textContent);
const selected = (host: HTMLElement) => host.querySelector('[aria-selected="true"] .n')?.textContent;
const tab = (host: HTMLElement, at: number) => host.children[at] as HTMLElement;
const drag = (type: string) => Object.assign(new Event(type, { bubbles: true, cancelable: true }), { dataTransfer: null });

/** 名前の変更を始め、入力して、キーを押す。 */
function type(value: string, key: string, options: KeyboardEventInit = {}): void {
  const input = document.querySelector("input")!;
  input.value = value;
  input.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, ...options }));
}

test("project_switches_sessions", () => {
  expect([names(hosts.projects), names(hosts.sessions)]).toEqual([
    ["甲", "乙"],
    ["セッション 1", "セッション 2", "セッション 3"],
  ]);
  tab(hosts.projects, 1).click();
  expect([selected(hosts.projects), names(hosts.sessions)]).toEqual(["乙", ["セッション 4"]]);
  tab(hosts.projects, 0).click();
  tab(hosts.sessions, 2).click();
  expect(selected(hosts.sessions)).toBe("セッション 3");
  expect(workspace.project!.layout.panes).toEqual([3]);
  expect(actions.selected).toHaveBeenCalledTimes(3);

  // 上段は、中のセッションの最も優先度の高い状態
  workspace.setStatus(2, { state: "waiting", reason: null, alive: true });
  tabs.render();
  const marks = (host: HTMLElement) => [...host.querySelectorAll(".mark")].map((mark) => mark.textContent);
  expect([marks(hosts.projects), marks(hosts.sessions)]).toEqual([
    ["！", "✓"],
    ["✓", "！", "✓"],
  ]);
});

test("rename_reverts", () => {
  const target = tab(hosts.sessions, 1);
  const start = () => target.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
  start();
  type("  ", "Enter");
  expect(names(hosts.sessions)[1]).toBe("セッション 2");
  start();
  type("画面修正", "Escape");
  expect(names(hosts.sessions)[1]).toBe("セッション 2");
  expect(actions.changed).not.toHaveBeenCalled();

  // 変換の確定の Enter では終わらず、途中で状態が変わっても入力は消えない
  start();
  type("画面", "Enter", { isComposing: true });
  workspace.setStatus(2, { state: "running", reason: null, alive: true });
  tabs.render();
  expect(document.querySelector("input")!.value).toBe("画面");
  type(" 画面修正 ", "Enter");
  expect([names(hosts.sessions)[1], workspace.projects[0]!.sessions[1]!.name]).toEqual(["画面修正", "画面修正"]);
  expect(actions.changed).toHaveBeenCalledTimes(1);

  // F2 は操作中のセッション、上段の操作中はプロジェクトが対象。別の場所の選択でも確定する
  tabs.rename();
  type("最初", "Enter");
  expect(names(hosts.sessions)[0]).toBe("最初");
  tab(hosts.projects, 1).focus();
  tabs.rename();
  document.querySelector("input")!.value = "受注";
  document.querySelector("input")!.blur();
  expect(names(hosts.projects)).toEqual(["甲", "受注"]);
});

test("reorder_same_row_only", () => {
  tab(hosts.sessions, 0).dispatchEvent(drag("dragstart"));
  const over = drag("dragover");
  tab(hosts.sessions, 2).dispatchEvent(over);
  expect(over.defaultPrevented).toBe(true);
  tab(hosts.sessions, 2).dispatchEvent(drag("drop"));
  expect(names(hosts.sessions)).toEqual(["セッション 2", "セッション 3", "セッション 1"]);
  expect(selected(hosts.sessions)).toBe("セッション 1");

  // 下段のタブは、上段では受け取らない
  tab(hosts.sessions, 0).dispatchEvent(drag("dragstart"));
  const other = drag("dragover");
  tab(hosts.projects, 1).dispatchEvent(other);
  tab(hosts.projects, 1).dispatchEvent(drag("drop"));
  tab(hosts.sessions, 0).dispatchEvent(drag("dragend"));
  expect(other.defaultPrevented).toBe(false);
  expect(names(hosts.projects)).toEqual(["甲", "乙"]);
  expect(actions.changed).toHaveBeenCalledTimes(1);
});

test("close_does_not_select", () => {
  const button = hosts.sessions.querySelector<HTMLElement>('[aria-label="セッション 2の終了"]')!;
  button.click();
  expect(actions.close).toHaveBeenCalledExactlyOnceWith(2);
  expect(selected(hosts.sessions)).toBe("セッション 1");
  expect(hosts.projects.querySelector(".x")).toBeNull();
});
