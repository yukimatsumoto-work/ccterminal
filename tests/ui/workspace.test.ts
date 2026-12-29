import { expect, test } from "vitest";
import type { Project, State } from "../../src/ipc";
import { clampRatio, Workspace } from "../../src/workspace";

function project(path: string, tabs: number[], panes = [tabs[0]!]): Project {
  return {
    path,
    name: path.split("\\").pop()!,
    active: false,
    sessions: tabs.map((tab_id) => ({ tab_id, name: `セッション ${tab_id}` })),
    layout: { panes, active: panes[0]!, col_ratio: 0.5, row_ratio: 0.5 },
  };
}

const set = (workspace: Workspace, tab: number, state: State) =>
  workspace.setStatus(tab, { state, reason: state === "none" ? "late" : null, alive: true });
const panes = (workspace: Workspace) => workspace.project!.layout.panes;

test("parent_state_priority", () => {
  const workspace = new Workspace([project("C:\\work\\a", [1, 2, 3, 4, 5]), project("C:\\work\\b", [6])]);
  const state = () => workspace.projectState(workspace.projects[0]!);
  for (const tab of [1, 2, 3, 4, 5]) set(workspace, tab, "none");
  expect(state()).toBe("none");
  // 後の行ほど優先度が高い
  for (const [tab, next] of [
    [1, "done"],
    [2, "running"],
    [3, "waiting"],
    [4, "error"],
  ] as const) {
    set(workspace, tab, next);
    expect(state()).toBe(next);
  }
  // ほかのプロジェクトには影響しない
  expect(workspace.projectState(workspace.projects[1]!)).toBe("done");
  expect(workspace.counts()).toEqual({ running: 1, waiting: 1, done: 2, error: 1, none: 1 });
});

test("state_before_response_is_kept", () => {
  const workspace = new Workspace();
  // 開始の応答より先に届いた知らせ
  set(workspace, 1, "running");
  expect(workspace.counts().running).toBe(0);
  workspace.started(1, "done", null);
  workspace.add("C:\\work\\a", { tab_id: 1, name: "セッション 1" });
  expect(workspace.status(1).state).toBe("running");

  // 開き直しでは、終了した CLI の状態を残さない
  workspace.setStatus(1, { state: "error", reason: null, alive: false });
  workspace.starting(1);
  workspace.started(1, "none", "old");
  expect(workspace.status(1)).toEqual({ state: "none", reason: "old", alive: true });
});

test("split_adds_next", () => {
  const workspace = new Workspace([project("C:\\work\\a", [1, 2, 3, 4], [3])]);
  workspace.split();
  expect(panes(workspace)).toEqual([3, 1]);
  expect(workspace.session!.tab_id).toBe(1);
  workspace.split();
  expect(panes(workspace)).toEqual([3, 1, 2]);

  workspace.unsplit(2);
  expect(panes(workspace)).toEqual([3, 1]);
  expect(workspace.session!.tab_id).toBe(3);
  expect(workspace.project!.sessions).toHaveLength(4);
  workspace.unsplit(1);
  workspace.unsplit(3);
  expect(panes(workspace)).toEqual([3]);
});

test("split_limit", () => {
  const workspace = new Workspace([project("C:\\work\\a", [1, 2, 3, 4, 5])]);
  for (let count = 1; count < 4; count++) {
    expect(workspace.splitBlocked).toBeNull();
    workspace.split();
  }
  expect(workspace.splitBlocked).toBe("full");
  workspace.split();
  expect(panes(workspace)).toEqual([1, 2, 3, 4]);

  // 4つを表示中に開始したセッションは、4つ目の領域に入れ替える
  workspace.add("c:\\WORK\\a\\", { tab_id: 6, name: "セッション 6" });
  expect(workspace.projects).toHaveLength(1);
  expect(panes(workspace)).toEqual([1, 2, 3, 6]);
  expect(new Workspace([project("C:\\work\\b", [1])]).splitBlocked).toBe("empty");
  expect(new Workspace().splitBlocked).toBe("empty");
});

test("band_reappears_on_increase", () => {
  const workspace = new Workspace([project("C:\\work\\a", [1, 2, 3])]);
  expect(workspace.bandVisible).toBe(false);
  workspace.setStatus(1, { state: "none", reason: "old", alive: true });
  set(workspace, 2, "none");
  expect(workspace.bandVisible).toBe(true);
  expect(workspace.unavailable()).toEqual({ old: 1, late: 1 });

  workspace.dismissBand();
  expect(workspace.bandVisible).toBe(false);
  // 減ったときと、ほかの状態の変化では、再表示しない
  set(workspace, 2, "done");
  set(workspace, 3, "running");
  expect(workspace.bandVisible).toBe(false);
  // 増えたとき。一度受け取れたセッションも含む
  set(workspace, 2, "none");
  expect(workspace.bandVisible).toBe(true);
  workspace.dismissBand();
  set(workspace, 3, "none");
  expect(workspace.bandVisible).toBe(true);

  // 該当がなくなると、自動で消える
  for (const tab of [1, 2, 3]) set(workspace, tab, "done");
  expect(workspace.bandVisible).toBe(false);
});

test("tabs_select_move_and_remove", () => {
  const second = { ...project("C:\\work\\b", [4, 5], [4]), active: true };
  const workspace = new Workspace([project("C:\\work\\a", [1, 2, 3], [1, 2]), second]);
  expect(workspace.project!.name).toBe("b");

  workspace.moveProject(1, 0);
  expect(workspace.projects.map(({ name }) => name)).toEqual(["b", "a"]);
  expect(workspace.project!.name).toBe("b");

  // 表示済みのときは操作の対象だけを変え、表示していないときは操作中の領域を入れ替える
  workspace.selectSession(2);
  expect(panes(workspace)).toEqual([1, 2]);
  workspace.selectSession(3);
  expect(panes(workspace)).toEqual([1, 3]);
  workspace.moveSession(2, 0);
  expect(workspace.project!.sessions.map(({ tab_id }) => tab_id)).toEqual([3, 1, 2]);

  workspace.remove(3);
  expect(panes(workspace)).toEqual([1]);
  expect(workspace.session!.tab_id).toBe(1);
  workspace.remove(1);
  expect(panes(workspace)).toEqual([2]);
  workspace.remove(2);
  expect(workspace.project!.name).toBe("b");
  workspace.remove(4);
  workspace.remove(5);
  expect(workspace.project).toBeUndefined();
  expect(workspace.session).toBeUndefined();
});

test("names_and_saved_layout", () => {
  const workspace = new Workspace();
  workspace.add("C:\\work\\備品貸出\\", { tab_id: 1, name: "セッション 1" });
  workspace.add("D:\\", { tab_id: 2, name: "検索修正" });
  workspace.add("C:\\work\\c", { tab_id: 3, name: "再開" }, "閉じた時点の名前");
  expect(workspace.projects.map(({ name }) => name)).toEqual(["備品貸出", "D:\\", "閉じた時点の名前"]);

  const target = workspace.projects[0]!;
  expect(workspace.rename(target, " 　 ")).toBe(false);
  expect(workspace.rename(target, " 貸出 ")).toBe(true);
  workspace.selectProject(0);
  workspace.selectProject(9);
  workspace.setRatio("col_ratio", 0.95);
  // フォルダのパスは送らない
  expect(workspace.saved()[0]).toEqual({
    name: "貸出",
    active: true,
    sessions: [{ tab_id: 1, name: "セッション 1" }],
    layout: { panes: [1], active: 1, col_ratio: 0.8, row_ratio: 0.5 },
  });
  expect(workspace.saved().map(({ active }) => active)).toEqual([true, false, false]);
  expect([0, 0.2, 0.8, Number.NaN].map(clampRatio)).toEqual([0.2, 0.2, 0.8, 0.5]);
});
