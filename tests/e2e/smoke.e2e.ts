import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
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
    .catch(async () => {
      const traffic = await app.browser.execute(readTraffic, folder).catch(String);
      throw new Error(`表示されない: ${selector} ${JSON.stringify(found)}\n通信: ${JSON.stringify(traffic)}`);
    });
}

/**
 * 失敗の原因を調べるための、画面と Rust の間の通信の状態。
 * Tauri は、通信が1回失敗すると、以後は fetch を使わない経路に切り替える。その後は `choose` の差し替えが効かない。
 */
async function readTraffic(path: string) {
  const { calls = [], __TAURI_INTERNALS__ } = window as any;
  const recent = calls.slice(-20).map((call: string[]) => call.join(" "));
  const before = calls.length;
  const answer = await Promise.race([
    __TAURI_INTERNALS__.invoke("check_folder", { path }).then(() => "応答あり", String),
    new Promise((done) => setTimeout(done, 2000, "応答なし")),
  ]);
  return { recent, answer, route: calls.length > before ? "fetch" : "fetch 以外、または記録の開始前" };
}

/** Windows のフォルダ選択の画面は操作できないため、選んだ結果だけを差し替える。命令の名前と結果も記録する。 */
const choose = (path: string) =>
  app.browser.execute((path) => {
    const original = window.fetch;
    const calls: string[][] = ((window as any).calls = []);
    window.fetch = async (input, init) => {
      const call = [String(input).split("/").pop()!, "待ち"];
      calls.push(call);
      try {
        const response = String(input).endsWith("/pick_folder")
          ? Response.json({ path }, { headers: { "Tauri-Response": "ok" } })
          : await original(input, init);
        call[1] = String(response.status);
        return response;
      } catch (error) {
        call[1] = String(error);
        throw error;
      }
    };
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

test("history_flow", async () => {
  // ほかのターミナルでの会話の記録。名前のある会話と、最後の指示だけの会話
  const place = join(home.claude, "projects", "other");
  mkdirSync(place, { recursive: true });
  const record = (id: string, hour: number, last: object) => {
    const first = { type: "user", cwd: folder, entrypoint: "cli", timestamp: `2026-12-29T0${hour}:00:00.000Z` };
    writeFileSync(join(place, `${id}.jsonl`), [first, last].map((row) => `${JSON.stringify(row)}\n`).join(""));
  };
  const named = "aaaaaaaa-1111-4111-8111-111111111111";
  const unnamed = "bbbbbbbb-1111-4111-8111-111111111111";
  record(named, 2, { type: "ai-title", aiTitle: "貸出一覧の修正" });
  record(unnamed, 1, { type: "last-prompt", lastPrompt: "棚卸しの手順をまとめて" });

  const rows = ".clist .cr span:first-child";
  const open = async (name: string) => {
    await click(".sub > .btn");
    await until(".start h1", (found) => found[0] === "セッション開始");
    await click(".pick .btn");
    await until(".start h2", (found) => found[0] === "このフォルダの履歴");
    await until(rows, (found) => found.includes(name));
    await app.browser.execute((name) => {
      const cells = [...document.querySelectorAll<HTMLElement>(".clist .cr")];
      cells.find((row) => row.firstElementChild!.textContent === name)!.click();
    }, name);
  };
  await choose(folder);
  await open("貸出一覧の修正");
  await until(TABS, (found) => found.at(-1) === "貸出一覧の修正");
  await until(SCREENS, (found) => found.some((screen) => screen.includes(`再開: ${named}`)));
  await open("棚卸しの手順をまとめて");
  await until(TABS, (found) => found.at(-1) === "セッション 3");
  await until(SCREENS, (found) => found.some((screen) => screen.includes(`再開: ${unnamed}`)));
  expect(JSON.stringify(saved())).not.toContain("棚卸し");
});

test("closed_just_now", async () => {
  // 番号の確認に時間がかかる間に開いても、直前に閉じたセッションが一覧に出る
  writeFileSync(join(home.claude, "agents_delay_ms"), "1000");
  const close = async (name: string) => {
    const at = (await texts(TABS)).indexOf(name);
    await app.browser.execute((at) => document.querySelectorAll<HTMLElement>(".stab .x")[at]!.click(), at);
    await until(TABS, (found) => !found.includes(name));
    await click(".sub > .btn");
    await until(".start h1", (found) => found[0] === "セッション開始");
  };
  await close("セッション 3");
  await until(".clist .cr span:nth-child(2)", (found) => found[0] === "セッション 3");
  await click(".go .btn.plain");

  await close("貸出一覧の修正");
  await click(".pick .btn");
  await until(".start h2", (found) => found[0] === "このフォルダの履歴");
  await until(".clist .cr span:first-child", (found) => found.includes("貸出一覧の修正"));
});

test("split_keeps_bottom", async () => {
  writeFileSync(join(home.claude, "agents_delay_ms"), "0");
  await start();
  await until(SCREENS, (found) => found.some((screen) => screen.includes("開始:")));
  const name = (await texts('.stab[aria-selected="true"] .n'))[0]!;
  // 1つだけの表示には入り、3分割の上の段には入りきらない長さの会話
  for (let count = (await texts(SCREENS)).length; count > 1; count--) {
    await click(".pane:not([hidden]):not(.on) .pane-h .x");
    await until(SCREENS, (found) => found.length === count - 1);
  }
  await app.browser.pause(300);
  await click(".pane.on .pane-h");
  for (let line = 1; line <= 25; line++) {
    await app.browser.keys([...`会話${line}`, "Enter"]);
    await until(SCREENS, ([screen]) => screen!.includes(`受信: 会話${line}`));
  }

  // 2分割からのセッションの追加では、隠れた後の再表示と同時に縮む。それでも最後の行が見える
  await click(".sub .right .btn:first-child");
  await until(SCREENS, (found) => found.length === 2);
  await app.browser.pause(300);
  await start();
  await until(SCREENS, (found) => found.length === 3);
  await app.browser.pause(500);
  const at = (await texts(".pane-h > span:not(.st, .mark)")).indexOf(name);
  expect((await texts(SCREENS))[at]).toContain("受信: 会話25");
});

test("programs_not_opened", async () => {
  // 動いたときに、印のファイルを作る。種類のない名前では、隣の同じ名前のプログラムが動く
  const mark = join(folder, "ran.txt");
  for (const name of ["確認.cmd", "手順.cmd"]) writeFileSync(join(folder, name), '@echo 1> "%~dp0ran.txt"\r\n');
  writeFileSync(join(folder, "手順"), "");
  await click(".sub .right .btn:nth-child(2)");
  const ran: string[] = [];
  for (const name of ["確認.cmd", "手順"]) {
    await until(".tree [data-path]", (found) => found.some((row) => row.endsWith(name)));
    await click(`.tree [data-path="${name}"]`);
    await until(".acts .sel", ([text]) => text === `選択中：${name}`);
    await click(".acts .btn:nth-of-type(2)");
    await app.browser.pause(1500);
    if (existsSync(mark)) {
      ran.push(name);
      rmSync(mark);
    }
  }
  expect(ran).toEqual([]);
  await until(".acts .why", (found) => found.some((text) => text.startsWith("実行できる種類のファイル")));
});

test("stays_in_app", async () => {
  // 移動先への要求は、止める前に WebView2 が送ることがある。画面が残ることだけを確かめる
  const server = createServer((_, response) => response.end("外のページ"));
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  try {
    const { port } = server.address() as AddressInfo;
    const [address, tabs] = [await app.browser.getUrl(), await texts(TABS)];
    expect(tabs.length).toBeGreaterThan(0);
    await app.browser.execute((url) => void location.assign(url), `http://127.0.0.1:${port}/`);
    await app.browser.pause(1500);
    expect(await app.browser.getUrl()).toBe(address);
    expect(await texts(TABS)).toEqual(tabs);
  } finally {
    server.closeAllConnections();
    server.close();
  }
});
