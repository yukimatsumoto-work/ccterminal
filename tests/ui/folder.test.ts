import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeAll, beforeEach, expect, test } from "vitest";
import { FolderPanel } from "../../src/folder";
import type { Entry, ListFolder } from "../../src/ipc";
import { Workspace } from "../../src/workspace";

let host: HTMLElement;
let workspace: Workspace;
let panel: FolderPanel;
let files: Record<string, Entry[] | string>;
let listed: string[];
let watched: [string, string[]][];

beforeAll(() => {
  // jsdom にない機能
  (globalThis as { CSS?: unknown }).CSS ??= { escape: (text: string) => text.replace(/["\\]/g, "\\$&") };
});

const folder = (name: string): Entry => ({ name, is_folder: true, hidden: false });
const file = (name: string): Entry => ({ name, is_folder: false, hidden: name.startsWith(".") });

beforeEach(async () => {
  listed = [];
  watched = [];
  files = {
    "甲:": [folder("src"), folder("資料"), file(".env"), file("README.md")],
    "甲:src": [folder("画面"), file("検索.ts")],
    "甲:src/画面": [file("一覧.tsx")],
    "甲:資料": "folder_denied",
    "乙:": [file("メモ.md")],
  };
  mockIPC((command, args) => {
    if (command === "watch_folders") {
      const { project_path, folders } = args as unknown as { project_path: string; folders: string[] };
      watched.push([project_path, folders]);
      return null;
    }
    const { project_path, relative_path, show_hidden } = args as unknown as ListFolder;
    listed.push(relative_path);
    const list = files[`${project_path.slice(-1)}:${relative_path}`] ?? "folder_not_found";
    if (typeof list === "string") throw list;
    return { entries: list.filter(({ hidden }) => show_hidden || !hidden) };
  });
  host = document.body.appendChild(document.createElement("aside"));
  host.hidden = true;
  workspace = new Workspace();
  workspace.add("C:\\work\\乙", { tab_id: 2, name: "セッション 1" });
  workspace.add("C:\\work\\甲", { tab_id: 1, name: "セッション 1" });
  panel = new FolderPanel(host, workspace);
  panel.toggle();
  await settled();
});

afterEach(() => {
  clearMocks();
  document.body.replaceChildren();
});

const settled = () => new Promise((done) => setTimeout(done, 5));
const tree = () => [...host.querySelector(".tree")!.children].map((row) => row.textContent);
const row = (path: string) => host.querySelector<HTMLElement>(`[data-path="${path}"]`)!;
async function press(path: string): Promise<void> {
  row(path).click();
  await settled();
}

test("expand_updates_watch", async () => {
  expect(host.querySelector(".fh .p")!.textContent).toBe("C:\\work\\甲");
  expect(tree()).toEqual(["▸src", "▸資料", "README.md"]);
  expect(watched).toEqual([["C:\\work\\甲", [""]]]);

  await press("src");
  await press("src/画面");
  expect(tree()).toEqual(["▾src", "▾画面", "一覧.tsx", "検索.ts", "▸資料", "README.md"]);
  expect(row("src/画面").getAttribute("aria-level")).toBe("2");
  expect(watched.at(-1)).toEqual(["C:\\work\\甲", ["", "src", "src/画面"]]);

  // 上のフォルダを閉じると、中のフォルダの監視も外れる。開くと、中も元どおりになる
  await press("src");
  expect([tree().length, watched.at(-1)![1]]).toEqual([3, [""]]);
  await press("src");
  expect([tree().length, watched.at(-1)![1]]).toEqual([6, ["", "src/画面", "src"]]);

  // プロジェクトの切り替え、すべてのセッションの終了、一覧の終了
  workspace.selectProject(0);
  panel.render();
  await settled();
  expect([tree(), watched.at(-1)]).toEqual([["メモ.md"], ["C:\\work\\乙", [""]]]);
  workspace.remove(1);
  workspace.remove(2);
  panel.render();
  await settled();
  expect([tree(), watched.at(-1)]).toEqual([[], ["C:\\work\\乙", []]]);
  workspace.add("C:\\work\\甲", { tab_id: 3, name: "セッション 1" });
  panel.render();
  await settled();
  panel.toggle();
  await settled();
  expect([host.hidden, watched.at(-1)]).toEqual([true, ["C:\\work\\甲", []]]);
});

test("refresh_changed_only", async () => {
  await press("src");
  await press("README.md");
  listed = [];
  files["甲:src"] = [file("検索.ts"), file("追加.ts")];
  files["甲:"] = [folder("src")];
  // 開いていないフォルダの知らせは、読み直さない
  await panel.refresh(["src", "資料"]);
  expect(listed).toEqual(["src"]);
  expect(tree()).toEqual(["▾src", "検索.ts", "追加.ts", "▸資料", "README.md"]);
  expect(row("README.md").getAttribute("aria-selected")).toBe("true");

  // 消えた項目は、選択と監視から外す
  await panel.refresh([""]);
  expect(tree()).toEqual(["▾src", "検索.ts", "追加.ts"]);
  files["甲:"] = [];
  await panel.refresh([""]);
  await settled();
  expect([tree(), watched.at(-1)![1]]).toEqual([[], [""]]);
});

test("denied_message", async () => {
  await press("資料");
  expect(tree()).toEqual(["▸src", "▾資料", "このフォルダを閲覧できません。", "README.md"]);
  await press("資料");
  expect(tree()).toHaveLength(3);
  // プロジェクトのフォルダそのものがなくなったとき
  delete files["甲:"];
  await panel.refresh([""]);
  expect(tree()).toEqual(["フォルダが見つかりません：C:\\work\\甲"]);
});

test("hidden_files_toggle", async () => {
  await press("src");
  listed = [];
  host.querySelector("input")!.click();
  await settled();
  expect(listed).toEqual(["", "src"]);
  expect(tree()).toContain(".env");
  expect(row(".env").className).toBe("row hid");
  host.querySelector("input")!.click();
  await settled();
  expect(tree()).not.toContain(".env");
});
