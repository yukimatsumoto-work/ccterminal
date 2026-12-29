import { afterEach, expect, test } from "vitest";
import { ask, confirmClose, confirmExit, showBroken, showSaveFailed } from "../../src/dialogs";
import { forkText } from "../../src/text";

const dialog = () => document.querySelector<HTMLElement>('[role="dialog"]');
const buttons = () => [...dialog()!.querySelectorAll("button")];
const settled = () => new Promise((done) => setTimeout(done));
const press = (key: string, options: KeyboardEventInit = {}) =>
  document.activeElement!.dispatchEvent(
    new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...options }),
  );

/** 表示されたダイアログの題、本文、ボタン。 */
async function shown() {
  await settled();
  const box = dialog();
  return box && [box.querySelector("h2")!.textContent, box.querySelector("p")!.textContent, buttons().map((b) => b.textContent)];
}

afterEach(async () => {
  while (dialog()) {
    buttons()[0]!.click();
    await settled();
  }
  document.body.replaceChildren();
});

test("confirm_by_state", async () => {
  // 作業が止まらない状態は、確認しない
  expect(await confirmClose("画面修正", "done")).toBe(true);
  expect(await confirmClose("画面修正", "error")).toBe(true);
  expect(dialog()).toBeNull();

  const running = confirmClose("画面修正", "running");
  expect(await shown()).toEqual(["セッション「画面修正」の終了", "実行中の作業は止まります。", ["取り消し", "終了"]]);
  expect(document.activeElement).toBe(buttons()[0]);
  buttons()[1]!.click();
  expect(await running).toBe(true);
  expect(dialog()).toBeNull();

  const waiting = confirmClose("画面修正", "waiting");
  expect((await shown())![1]).toBe("入力待ちの作業は止まります。");
  buttons()[0]!.click();
  expect(await waiting).toBe(false);

  const none = confirmClose("画面修正", "none");
  expect((await shown())![1]).toContain("作業中かどうかを確認できません。");
  press("Escape");
  expect(await none).toBe(false);
});

test("exit_confirm_counts", async () => {
  const counts = { running: 0, waiting: 0, done: 2, error: 1, none: 0 };
  expect(await confirmExit(counts)).toBe(true);
  expect(dialog()).toBeNull();

  const exit = confirmExit({ ...counts, running: 2, waiting: 1, none: 1 });
  const [title, body] = (await shown())!;
  expect(title).toBe("ccterminal の終了");
  expect(body).toBe(
    "実行中か入力待ちのセッションが 3件あり、作業は止まります。受け取りなしのセッションが 1件あり、作業中のときは止まります。次に開いたとき、配置と会話の続きを表示します。",
  );
  // 表示中にもう一度終了しても、二重に表示しない
  expect(await confirmExit({ ...counts, running: 1 })).toBe(false);
  expect(document.querySelectorAll('[role="dialog"]')).toHaveLength(1);
  buttons()[1]!.click();
  expect(await exit).toBe(true);
});

test("store_error_dialogs", async () => {
  const broken = showBroken("settings.broken-20261229-0930.json");
  const failed = showSaveFailed();
  void showSaveFailed();
  // 重なったときは、順に1つずつ表示する
  const [title, body, labels] = (await shown())!;
  expect([title, labels]).toEqual(["保存した配置の読み取り失敗", ["閉じる"]]);
  expect(body).toContain("settings.broken-20261229-0930.json");
  buttons()[0]!.click();
  await broken;
  expect((await shown())![0]).toBe("配置の保存失敗");
  buttons()[0]!.click();
  await failed;
  await settled();
  expect(dialog()).toBeNull();
});

test("focus_stays_and_returns", async () => {
  const input = document.body.appendChild(document.createElement("input"));
  input.focus();
  const fork = ask(forkText("画面修正"), "primary");
  await settled();
  const [cancel, ok] = buttons();
  expect(ok!.className).toBe("btn primary");
  press("Tab");
  expect(document.activeElement).toBe(ok);
  press("Tab");
  expect(document.activeElement).toBe(cancel);
  press("Tab", { shiftKey: true });
  expect(document.activeElement).toBe(ok);
  cancel!.click();
  expect(await fork).toBe(false);
  expect(document.activeElement).toBe(input);
});
