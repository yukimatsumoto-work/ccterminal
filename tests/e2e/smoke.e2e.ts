import { mkdirSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import { createHome, type Home, launch, type Running } from "./driver";

let home: Home;
let app: Running;
let folder: string;

beforeAll(async () => {
  home = createHome();
  folder = join(home.root, "備品貸出 ツール");
  mkdirSync(folder);
  app = await launch(home);
});

afterAll(async () => {
  await app?.stop();
  home.remove();
});

const click = (selector: string) =>
  app.browser.execute((query) => document.querySelector<HTMLElement>(query)!.click(), selector);

/** 表示中の部品の文字。空白の違いは無視する。 */
const texts = (selector: string) =>
  app.browser.execute(
    (query) =>
      [...document.querySelectorAll<HTMLElement>(query)]
        .filter((item) => item.offsetParent !== null)
        .map((item) => item.textContent!.replace(/\s+/g, " ").trim()),
    selector,
  );

async function until(selector: string, accept: (found: string[]) => boolean): Promise<void> {
  let found: string[] = [];
  await app.browser
    .waitUntil(async () => accept((found = await texts(selector))), { timeout: 15_000, interval: 100 })
    .catch(() => {
      throw new Error(`表示されない: ${selector} ${JSON.stringify(found)}`);
    });
}

/** Windows のフォルダ選択の画面は操作できないため、選んだ結果だけを差し替える。 */
const choose = (path: string) =>
  app.browser.execute((path) => {
    const original = window.fetch;
    window.fetch = (input, init) =>
      String(input).endsWith("/pick_folder")
        ? Promise.resolve(Response.json({ path }, { headers: { "Tauri-Response": "ok" } }))
        : original(input, init);
  }, path);

async function start(): Promise<void> {
  await click(".sub > .btn");
  await until(".start h1", (found) => found[0] === "セッション開始");
  await click(".pick .btn");
  await until(".pick output", (found) => found[0] === folder);
  await click(".go .btn.primary");
}

/** 動作中の代役の数。 */
function running(): number {
  const alive = (name: string) => {
    try {
      return process.kill(Number.parseInt(name, 10), 0);
    } catch {
      return false;
    }
  };
  return readdirSync(join(home.claude, "live")).filter(alive).length;
}

const saved = () => JSON.parse(readFileSync(join(home.settings, "settings.json"), "utf8"));
const TABS = ".stab .n";
const STATES = ".pane-h .st";
const SCREENS = ".pane .xterm-rows";

test("main_flow", async () => {
  // 開始
  await choose(folder);
  await start();
  await until(SCREENS, ([screen]) => /開始: [0-9a-f-]{36}/.test(screen ?? ""));
  expect(await texts(".ptab .n")).toEqual(["備品貸出 ツール"]);
  expect(await texts(TABS)).toEqual(["セッション 1"]);

  // 入力と、状態の変化
  await app.browser.keys([..."こんにちは"]);
  await app.browser.keys("Enter");
  await until(SCREENS, ([screen]) => screen!.includes("受信: こんにちは"));
  await until(STATES, ([state]) => state === "完了");
  await app.browser.keys([..."ask"]);
  await app.browser.keys("Enter");
  await until(STATES, ([state]) => state === "入力待ち");
  await app.browser.keys(["1", "Enter"]);
  await until(STATES, ([state]) => state === "完了");

  // 2つ目を開始し、並べて表示する
  await start();
  await until(TABS, (found) => found.length === 2);
  await until(SCREENS, (found) => found.at(-1)!.includes("開始"));
  await app.browser.keys([..."work"]);
  await app.browser.keys("Enter");
  await until(STATES, (found) => found.at(-1) === "実行中");
  await click(".sub .right .btn:first-child");
  await until(SCREENS, (found) => found.length === 2);
  const { layout } = saved().projects[0];

  // 終了。実行中のセッションがあるため、確認する
  expect(running()).toBe(2);
  await click('[aria-label="アプリの終了"]');
  await until(".dlg h2", (found) => found.length === 1);
  await click(".dlg .btn.stop");
  await expect.poll(running, { timeout: 15_000 }).toBe(0);
  await app.stop();
  const before = saved();
  expect(before.projects[0].layout).toEqual(layout);
  const ids = before.projects[0].sessions.map((session: { conversation_id: string }) => session.conversation_id);

  // 復元。同じ会話の続きから、同じ配置で動く
  app = await launch(home);
  await until(SCREENS, (found) => found.length === 2 && found.every((screen) => screen.includes("再開")));
  expect(await texts(TABS)).toEqual(["セッション 1", "セッション 2"]);
  const screens = await texts(SCREENS);
  for (const id of ids) expect(screens.some((screen) => screen.includes(`再開: ${id}`))).toBe(true);
  await app.browser.keys([..."続き"]);
  await app.browser.keys("Enter");
  await until(SCREENS, (found) => found.some((screen) => screen.includes("受信: 続き")));
  expect(running()).toBe(2);
});
