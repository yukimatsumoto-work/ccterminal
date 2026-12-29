// 実物の Claude Code での確認。利用者の契約を使い、履歴に試験の会話が1件残る。
//
// 実物を起動する回数は、`real_start_and_resume` が2回（開始と再開）、`real_history_resume` が1回。アプリの設定は、試験用の一時フォルダに置く。
// フォルダの信頼は利用者の判断が必要なため、尋ねられたときは答えずに失敗とする。
import { mkdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import { createHome, type Home, launch, type Running } from "./driver";

const FOLDER = resolve(import.meta.dirname, "../../src-tauri/target/備品貸出 ツール");
const FIRST = "「はい」とだけ答えて。道具は使わない。";
const SECOND = "もう一度「はい」とだけ答えて。";
const THIRD = "最後に「はい」とだけ答えて。";

let home: Home;
let app: Running;

/** 設定が空の状態でアプリを起動する。 */
async function prepare(): Promise<void> {
  home = createHome();
  mkdirSync(FOLDER, { recursive: true });
  // 利用者のログインを使う。設定の保存先（APPDATA）は、試験用のまま
  for (const name of ["PATH", "FAKE_CLAUDE_DIR"]) delete home.env[name];
  Object.assign(home.env, {
    PATH: process.env.PATH ?? process.env.Path,
    USERPROFILE: process.env.USERPROFILE,
    ANTHROPIC_MODEL: "haiku",
  });
  app = await launch(home);
}

beforeAll(prepare);

afterAll(async () => {
  await app?.stop();
  home.remove();
});

const click = (selector: string) =>
  app.browser.execute((query) => document.querySelector<HTMLElement>(query)!.click(), selector);

/** 表示中の部品の文字。折り返しと空白は除く。 */
const text = (selector: string) =>
  app.browser.execute(
    (query) => (document.querySelector<HTMLElement>(query)?.textContent ?? "").replace(/\s+/g, ""),
    selector,
  );
const SCREEN = ".pane .xterm-rows";
const STATE = ".pane-h .st";

async function until(what: string, accept: () => Promise<boolean>, timeout = 30_000): Promise<void> {
  await app.browser.waitUntil(accept, { timeout, interval: 100 }).catch(async () => {
    throw new Error(`${what}に届かない: ${await text(STATE)} ${await text(SCREEN)}`);
  });
}

/** 入力欄が出るまで待つ。フォルダの信頼を尋ねられたときは、何も入力しない。 */
async function ready(): Promise<void> {
  await until("入力欄", async () => {
    const screen = await text(SCREEN);
    if (/trustthisfolder|Doyoutrust|Accessingworkspace/i.test(screen)) throw new Error("フォルダの信頼の確認");
    return /[❯>]/.test(screen) && /ClaudeCode/i.test(screen);
  });
  await app.browser.pause(1500);
  expect(await text(SCREEN)).not.toMatch(/trustthisfolder|Doyoutrust|Accessingworkspace/i);
}

/** 指示を送り、実行中から完了に変わるまで待つ。 */
async function ask(instruction: string): Promise<void> {
  await app.browser.keys([...instruction]);
  await until("入力した文字", async () => (await text(SCREEN)).includes(instruction));
  // 続けて届いた改行は、貼り付けとして扱われる
  await app.browser.pause(500);
  await app.browser.keys("Enter");
  await until("実行中", async () => (await text(STATE)) === "実行中");
  await until("完了", async () => (await text(STATE)) === "完了", 90_000);
}

const session = () => JSON.parse(readFileSync(join(home.settings, "settings.json"), "utf8")).projects[0].sessions[0];

/** 開始画面で、試験のフォルダを選ぶ。Windows の画面は操作できないため、選んだ結果だけを差し替える。 */
async function choose(): Promise<void> {
  await app.browser.execute((path) => {
    const original = window.fetch;
    window.fetch = (input, init) =>
      String(input).endsWith("/pick_folder")
        ? Promise.resolve(Response.json({ path }, { headers: { "Tauri-Response": "ok" } }))
        : original(input, init);
  }, FOLDER);
  await click(".sub > .btn");
  await click(".pick .btn");
  await until("フォルダの確認", () =>
    app.browser.execute(() => !document.querySelector<HTMLButtonElement>(".go .btn.primary")!.disabled),
  );
}

test("real_start_and_resume", async () => {
  await choose();
  await click(".go .btn.primary");
  await ready();
  await ask(FIRST);
  expect(await text(SCREEN)).toContain(FIRST);
  await expect.poll(() => session().has_conversation, { timeout: 15_000 }).toBe(true);
  const { conversation_id } = session();

  // 終了と、会話の続きからの再開
  await click('[aria-label="アプリの終了"]');
  await app.browser.pause(3000);
  await app.stop();
  app = await launch(home);
  await until("前の会話の表示", async () => (await text(SCREEN)).includes(FIRST));
  await ready();
  expect(session().conversation_id).toBe(conversation_id);
  await ask(SECOND);
  expect(await text(SCREEN)).toContain(SECOND);
  expect(session().conversation_id).toBe(conversation_id);
  await click('[aria-label="アプリの終了"]');
  await app.browser.pause(3000);
});

// 前の試験の会話を使う。設定が空のアプリからは、ほかのターミナルでの会話と同じに見える
test("real_history_resume", async () => {
  await app.stop();
  home.remove();
  await prepare();
  await choose();
  const row = ".clist .cr span:first-child";
  await until("履歴", async () => (await text(row)) !== "");
  expect(await text(".start h2")).toBe("このフォルダの履歴");
  await click(".clist .cr");
  await until("前の会話の表示", async () => (await text(SCREEN)).includes("「はい」とだけ答えて"));
  await ready();
  const { conversation_id, name, has_conversation } = session();
  expect(has_conversation).toBe(true);
  expect(name).not.toContain("答えて");
  await ask(THIRD);
  expect(await text(SCREEN)).toContain(THIRD);
  expect(session().conversation_id).toBe(conversation_id);
  await click('[aria-label="アプリの終了"]');
  await app.browser.pause(3000);
});
