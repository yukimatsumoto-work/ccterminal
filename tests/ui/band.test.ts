import { afterEach, beforeEach, expect, test } from "vitest";
import { Band } from "../../src/band";
import { renderFooter } from "../../src/footer";
import type { Reason, State } from "../../src/ipc";
import { Workspace } from "../../src/workspace";

let host: HTMLElement;
let workspace: Workspace;
let band: Band;

beforeEach(() => {
  host = document.body.appendChild(document.createElement("div"));
  workspace = new Workspace();
  for (const tab_id of [1, 2, 3, 4]) workspace.add("C:\\work\\甲", { tab_id, name: `セッション ${tab_id}` });
  band = new Band(host, workspace);
});

afterEach(() => document.body.replaceChildren());

function set(tab: number, state: State, reason: Reason | null = null): void {
  workspace.setStatus(tab, { state, reason, alive: true });
  band.render();
}
const settled = () => new Promise((done) => setTimeout(done));

test("band_detail_by_reason", async () => {
  set(1, "none", "old");
  set(2, "none", "late");
  set(3, "none", "late");
  expect(host.hidden).toBe(false);
  expect(host.textContent).toContain("3件のセッションで、状態の色と通知を使えません。");
  host.querySelector<HTMLElement>(".btn")!.click();
  await settled();
  const dialog = document.querySelector<HTMLElement>('[role="dialog"]')!;
  expect(dialog.querySelector("h2")!.textContent).toBe("状態の受け取りなし（3件）");
  expect([...dialog.querySelectorAll("h3")].map((heading) => heading.textContent)).toEqual([
    "古い版の Claude Code：1件",
    "知らせが届かないセッション：2件",
  ]);
  expect(dialog.querySelector("code")!.textContent).toBe("claude update");
  dialog.querySelector("button")!.click();
  await settled();
});

test("band_auto_hides", () => {
  band.render();
  expect(host.hidden).toBe(true);
  set(1, "none", "late");
  expect(host.hidden).toBe(false);
  // 知らせが届くと、自動で消える
  set(1, "done");
  expect(host.hidden).toBe(true);

  // 閉じた後は、該当するセッションが増えたときだけ表示する
  set(1, "none", "late");
  host.querySelector<HTMLElement>('[aria-label="案内を閉じる"]')!.click();
  expect(host.hidden).toBe(true);
  set(2, "running");
  expect(host.hidden).toBe(true);
  set(2, "none", "late");
  expect(host.hidden).toBe(false);
});

test("footer_counts", () => {
  set(1, "running");
  set(2, "waiting");
  set(3, "none", "old");
  const footer = document.body.appendChild(document.createElement("footer"));
  renderFooter(footer, workspace);
  const text = () => [...footer.children].map((item) => item.textContent);
  expect(text()).toEqual([
    "▶実行中 1件",
    "！入力待ち 1件",
    "✓完了 1件",
    "×エラー・終了 0件",
    "？受け取りなし 1件",
    "全 4 セッション",
  ]);
  workspace.remove(1);
  renderFooter(footer, workspace);
  expect([text()[0], text()[5]]).toEqual(["▶実行中 0件", "全 3 セッション"]);
});
