import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { FolderPanel } from "../../src/folder";
import type { Reason, State } from "../../src/ipc";
import { Workspace } from "../../src/workspace";

const ENTRIES = [
  { name: "資料 一式", is_folder: true, hidden: false },
  { name: "README.md", is_folder: false, hidden: false },
];

let host: HTMLElement;
let workspace: Workspace;
let panel: FolderPanel;
let opened: [string, string][];
let failing: string | null;
const input = vi.fn<(tab: number, text: string) => void>();

beforeEach(async () => {
  input.mockClear();
  opened = [];
  failing = null;
  mockIPC((command, args) => {
    const { relative_path } = args as { relative_path: string };
    if (command === "list_folder") {
      return { entries: relative_path === "" ? ENTRIES : [{ name: "要件 メモ.md", is_folder: false, hidden: false }] };
    }
    if (command.startsWith("open_")) {
      opened.push([command, relative_path]);
      if (failing) throw failing;
    }
    return null;
  });
  host = document.body.appendChild(document.createElement("aside"));
  host.hidden = true;
  workspace = new Workspace();
  workspace.add("C:\\work\\甲", { tab_id: 1, name: "セッション 1" });
  panel = new FolderPanel(host, workspace, input);
  panel.toggle();
  await settled();
});

afterEach(() => {
  clearMocks();
  document.body.replaceChildren();
});

const settled = () => new Promise((done) => setTimeout(done, 5));
const buttons = () => [...host.querySelectorAll<HTMLButtonElement>(".acts .btn")];
const enabled = () => buttons().map((button) => !button.disabled);
const reasons = () =>
  [...host.querySelectorAll<HTMLElement>(".acts .why")].filter(({ hidden }) => !hidden).map((item) => item.textContent);
async function press(element: HTMLElement): Promise<void> {
  element.click();
  await settled();
}
const row = (path: string) => host.querySelector<HTMLElement>(`[data-path="${path}"]`)!;
function set(state: State, alive = true, reason: Reason | null = null): void {
  workspace.setStatus(1, { state, reason, alive });
  panel.render();
}

test("path_without_newline", async () => {
  await press(row("README.md"));
  await press(buttons()[2]!);
  await press(row("資料 一式"));
  await press(row("資料 一式/要件 メモ.md"));
  await press(buttons()[2]!);
  // 改行は付けない。空白を含むときだけ、引用符で囲む
  expect(input.mock.calls).toEqual([
    [1, "README.md "],
    [1, '"資料 一式/要件 メモ.md" '],
  ]);
});

test("path_disabled_reasons", async () => {
  await press(row("README.md"));
  expect([enabled(), reasons()]).toEqual([[true, true, true], []]);
  set("waiting");
  expect([enabled()[2], reasons()]).toEqual([false, ["入力待ちの間は、パス入力を使えません。"]]);
  set("error", false);
  expect([enabled()[2], reasons()]).toEqual([false, ["Claude Code の終了後は、パス入力を使えません。"]]);
  // 通信の失敗など、Claude Code が動作中のときは使える
  for (const state of ["error", "running", "none"] as const) {
    set(state);
    expect([enabled()[2], reasons()]).toEqual([true, []]);
  }
});

test("open_targets", async () => {
  expect(enabled()).toEqual([false, false, false]);
  await press(row("資料 一式"));
  // フォルダは、既定のアプリでは表示しない
  expect(enabled()).toEqual([true, false, true]);
  await press(buttons()[0]!);
  await press(row("資料 一式/要件 メモ.md"));
  await press(buttons()[0]!);
  await press(buttons()[1]!);
  expect(opened).toEqual([
    ["open_in_explorer", "資料 一式"],
    ["open_in_explorer", "資料 一式"],
    ["open_with_default_app", "資料 一式/要件 メモ.md"],
  ]);

  failing = "open_failed";
  await press(row("README.md"));
  await press(buttons()[1]!);
  expect(reasons()).toEqual(["「README.md」を表示できません。"]);
  await press(row("資料 一式"));
  expect(reasons()).toEqual([]);
});

test("blocked_file_guides", async () => {
  failing = "file_blocked";
  await press(row("README.md"));
  await press(buttons()[1]!);
  expect(reasons()).toEqual([
    "実行できる種類のファイルのため、ここでは開きません。必要なときは、エクスプローラーから開いてください。",
  ]);
  // 案内のとおり、エクスプローラーでの表示は使える
  expect(enabled()[0]).toBe(true);
});
