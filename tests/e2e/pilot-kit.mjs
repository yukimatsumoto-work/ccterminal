// 完成試験の共通の部品。結果と画像の記録、実物の Claude Code の起動回数の制限、画面の操作。
//
// 環境変数:
// - EVIDENCE_DIR（必須）: 結果の保存先の絶対パス。Git の管理下は使えない
// - RUN_ID、FEATURE_ID、PROCEDURE_ID、EXECUTOR: 結果に書く番号と実行者
// - CLI: `fake`（既定。代役での通し確認）か `real`（実物）
// - CCT_APP: 試験するアプリ。既定は、端末に入っているもの
import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { freemem } from "node:os";
import { isAbsolute, join, relative, resolve } from "node:path";
import { createHome, launch } from "./driver.ts";

export const ROOT = resolve(import.meta.dirname, "../..");
export const REAL = process.env.CLI === "real";
export const APP = process.env.CCT_APP ?? join(process.env.LOCALAPPDATA, "ccterminal", "ccterminal.exe");
/** 利用者が信頼を回答済みの、2つのフォルダ。 */
export const FOLDERS = [join(ROOT, "src-tauri/target/備品貸出 ツール"), join(ROOT, "prototype/state/work")];

const RUN_ID = process.env.RUN_ID ?? "r1";
const FEATURE_ID = process.env.FEATURE_ID ?? "ccterminal";
const PROCEDURE_ID = process.env.PROCEDURE_ID ?? (process.argv[1]?.includes("sessions16") ? "TP-04" : "TP-02");
const EXECUTOR = process.env.EXECUTOR ?? "開発担当";
/** 完成試験の全体で、実物を起動してよい回数。 */
const LIMIT = 185;
const MIN_FREE_GB = 4;

/** 試験の全体を止める理由。1件の不合格とは区別する。 */
export class Stop extends Error {}

function evidenceFolder() {
  const folder = process.env.EVIDENCE_DIR;
  if (!folder || !isAbsolute(folder)) {
    console.error("[ERROR] EVIDENCE_DIR を絶対パスで指定する");
    process.exit(2);
  }
  const inside = relative(ROOT, resolve(folder));
  if (!inside.startsWith("..") && !isAbsolute(inside)) {
    try {
      execFileSync("git", ["-C", ROOT, "check-ignore", "-q", join(folder, "x")], { stdio: "ignore" });
    } catch {
      console.error(`[ERROR] EVIDENCE_DIR が Git の管理下にある: ${folder}`);
      process.exit(2);
    }
  }
  mkdirSync(folder, { recursive: true });
  if (existsSync(join(folder, `findings_${PROCEDURE_ID}.json`))) {
    console.error("[ERROR] 同じ手順の結果が既にある。新しい RUN_ID にする");
    process.exit(2);
  }
  return resolve(folder);
}
export const EVIDENCE = evidenceFolder();

// ── 結果の記録 ──
const results = [];
const incidents = [];
const steps = [];
const measures = [];
const leftovers = [];

function record(tc, outcome, { severity = null, note = "", expected = "" } = {}) {
  const executed_at = new Date().toISOString();
  let incident_id = null;
  if (outcome === "fail") {
    incident_id = `INC-${FEATURE_ID}-${PROCEDURE_ID}-${String(incidents.length + 1).padStart(3, "0")}`;
    const context = { tc, procedure_id: PROCEDURE_ID, run_id: RUN_ID, occurred_at: executed_at, originator: EXECUTOR };
    incidents.push({ incident_id, ...context, severity, status: "未解決", expected, actual: note, related_to: null });
  }
  const context = { run_id: RUN_ID, procedure_id: PROCEDURE_ID, tc, executed_at, executor: EXECUTOR };
  results.push({ ...context, outcome, classification: null, severity, actual: note, incident_id });
  console.log(`${outcome === "pass" ? "OK" : "NG"} ${tc} ${note}`);
}

/** 1件の試験。`run` は実測値を返し、期待と違うときは例外を投げる。全体を止める理由のときは、結果を書かない。 */
export async function testCase(tc, expected, run) {
  try {
    record(tc, "pass", { note: await run(), expected });
  } catch (error) {
    if (error instanceof Stop) throw error;
    const failed = steps.findLast((step) => step.tc === tc && step.error);
    const where = failed ? `手順 ${failed.step}（${failed.label}）: ` : "";
    record(tc, "fail", { severity: "要修正", note: `${where}${error.message.split("\n")[0]}`, expected });
  }
}

export function check(accepted, what) {
  if (!accepted) throw new Error(what);
}

/** 合否に使わない実測値。 */
export function measure(name, value, unit) {
  measures.push({ name, value, unit });
  console.log(`-- ${name}: ${value} ${unit}`);
}

/** 試験の後に残るもの。 */
export const leave = (what) => leftovers.push(what);

// ── 起動回数と、中断の条件 ──
/** 起動回数の記録。結果の保存先と同じ並びに置く。 */
const COUNTER = join(EVIDENCE, "../test-suite/launches.json");
let planned = 0;
let used = 0;

/** この回で予定する、実物の起動回数。 */
export const plan = (count) => {
  planned = count;
};

/** 起動の前に呼ぶ。実物のときは、全体の回数をファイルに残す。 */
export function spend(count, why) {
  checkMemory();
  if (used + count > planned) throw new Stop(`予定の起動回数 ${planned} を超える: ${why}`);
  used += count;
  if (!REAL) return;
  if (!existsSync(COUNTER)) throw new Stop(`起動回数の記録がない: ${COUNTER}`);
  const log = JSON.parse(readFileSync(COUNTER, "utf8"));
  const total = log.reduce((sum, row) => sum + row.count, 0) + count;
  if (total > LIMIT) throw new Stop(`起動回数の上限 ${LIMIT} を超える: ${why}`);
  log.push({ at: new Date().toISOString(), run_id: RUN_ID, count, total, why });
  writeFileSync(COUNTER, JSON.stringify(log, null, 1));
}

export function checkMemory() {
  const free = freemem() / 1024 ** 3;
  if (free < MIN_FREE_GB) throw new Stop(`空きメモリが ${free.toFixed(1)}GB`);
}

/** 普段の設定の指紋。試験の前後で比べる。 */
function settingsHash() {
  const files = [
    join(process.env.APPDATA, "ccterminal", "settings.json"),
    join(process.env.USERPROFILE, ".claude", "settings.json"),
  ];
  const hash = (file) => createHash("sha256").update(readFileSync(file)).digest("hex");
  return files.map((file) => (existsSync(file) ? hash(file) : "なし")).join(" ");
}

const programs = () => {
  const rows = execFileSync("tasklist", ["/FO", "CSV", "/NH"], { encoding: "utf8" }).split(/\r?\n/);
  return rows.filter(Boolean).map((row) => {
    const [name, pid] = row.split('","');
    return { name: name.slice(1), pid: Number(pid) };
  });
};
export const running = (name) => programs().filter((program) => program.name === name).map(({ pid }) => pid);

/** 手順の全体を実行し、結果のファイルを書く。 */
export async function procedure(run) {
  const before = settingsHash();
  let aborted = null;
  try {
    for (const name of ["ccterminal.exe", "WindowsTerminal.exe"]) {
      if (running(name).length > 0) throw new Stop(`${name} が動いている`);
    }
    await run();
  } catch (error) {
    aborted = error.message;
    console.error("ABORTED:", error instanceof Stop ? aborted : error);
  } finally {
    for (const app of apps) await app.stop();
  }
  if (settingsHash() !== before) aborted = `${aborted ?? ""} 普段の設定が変わった`.trim();
  const count = (outcome) => results.filter((row) => row.outcome === outcome).length;
  const summary = {
    ...{ run_id: RUN_ID, procedure_id: PROCEDURE_ID, executor: EXECUTOR, cli: REAL ? "実物" : "代役（通し確認）" },
    app: APP,
    app_sha256: createHash("sha256").update(readFileSync(APP)).digest("hex"),
    executed_at: new Date().toISOString(),
    ...{ launches: used, pass_count: count("pass"), fail_count: count("fail"), aborted },
    ...{ results, incidents, steps, measures, leftovers },
  };
  writeFileSync(join(EVIDENCE, `findings_${PROCEDURE_ID}.json`), JSON.stringify(summary, null, 2));
  console.log(`合格 ${count("pass")} 不合格 ${count("fail")} 起動 ${used} 中断 ${aborted ?? "なし"}`);
  if (aborted) process.exitCode = 1;
}

// ── 代役と実物の違い ──
/** 指示の文。代役は行の端で折り返さないため、短い文にする。 */
export const say = (real, fake) => (REAL ? real : fake);
const strip = (text) => text.replace(/\s+/g, "");
const TRUST = /trustthisfolder|Doyoutrust|Accessingworkspace/i;

/** 実物の入力欄があるか。上下を線で挟まれた、「❯」で始まる行を探す。見出しは、会話が長いと画面の外に出る。 */
export const hasInput = (rows) =>
  rows.some((row, at) => /^[❯>]/.test(row) && /^─{10,}/.test(rows[at - 1] ?? "") && /^─{10,}/.test(rows[at + 1] ?? ""));

/** 試験用の利用者のフォルダ。実物のときは、利用者のログインを使う。 */
export function createUser() {
  const home = createHome();
  if (REAL) {
    for (const name of ["PATH", "FAKE_CLAUDE_DIR"]) delete home.env[name];
    Object.assign(home.env, {
      PATH: process.env.PATH ?? process.env.Path,
      USERPROFILE: process.env.USERPROFILE,
      ANTHROPIC_MODEL: "haiku",
      CLAUDE_CODE_DISABLE_AUTO_MEMORY: "1",
    });
  }
  leave(`一時フォルダ: ${home.root}`);
  return home;
}

// ── 画面の操作 ──
let shots = 0;
/** 動いているアプリ。途中で止まったときも、最後に終える。 */
const apps = new Set();

export class Screen {
  /** アプリを起動する。画面を操作できるまでの時間も測る。 */
  static async open(home) {
    checkMemory();
    const start = performance.now();
    const app = await launch(home, APP);
    apps.add(app);
    const screen = new Screen(app);
    await screen.until("アプリの画面", () => screen.browser.execute(() => document.querySelector(".foot") !== null));
    measure("アプリの起動（操作の道具の起動を含む）", Math.round(performance.now() - start), "ミリ秒");
    return screen;
  }

  constructor(app) {
    this.app = app;
    this.browser = app.browser;
  }

  async until(what, accept, timeout = 15_000) {
    let last;
    const read = async () => (last = await accept());
    await this.browser.waitUntil(read, { timeout, interval: 100 }).catch(() => {
      throw new Error(`${what}にならない（${timeout / 1000}秒）`);
    });
    return last;
  }

  /** 画面に見えている部品の文字。 */
  texts(selector) {
    return this.browser.execute(
      (query) =>
        [...document.querySelectorAll(query)]
          .filter((item) => item.offsetParent !== null)
          .map((item) => item.textContent.replace(/\s+/g, " ").trim()),
      selector,
    );
  }

  /** 画面に見えている部品。`text` があるときは、文字が一致するものだけ。 */
  async find(selector, text = null) {
    const found = await this.browser.execute(
      (query, text) =>
        [...document.querySelectorAll(query)].find(
          (item) => item.offsetParent !== null && (text === null || item.textContent.trim() === text),
        ) ?? null,
      selector,
      text,
    );
    check(found !== null, `画面にない: ${selector} ${text ?? ""}`);
    return this.browser.$(found);
  }

  async click(selector, text = null) {
    await (await this.find(selector, text)).click();
  }

  /** 1つの手順。終わった画面を画像に残す。 */
  async step(tc, step, label, run) {
    let error = null;
    let value;
    try {
      value = await run();
    } catch (caught) {
      error = caught;
    }
    const name = `${PROCEDURE_ID}_${String(++shots).padStart(2, "0")}_${tc}_s${step}${error ? "_error" : ""}.png`;
    const saved = await this.browser.saveScreenshot(join(EVIDENCE, name)).then(() => true, () => false);
    const at = new Date().toISOString();
    steps.push({ tc, step, label, screenshot: saved ? name : null, at, ...(error && { error: error.message }) });
    if (error) throw error;
    return value;
  }

  /** セッションの表示領域の、行ごとの文字。 */
  rows(name) {
    return this.browser.execute(
      (name) =>
        [
          ...([...document.querySelectorAll(".pane")]
            .find((item) => item.offsetParent !== null && item.getAttribute("aria-label") === name)
            ?.querySelectorAll(".xterm-rows > div") ?? []),
        ].map((row) => row.textContent.trim()),
      name,
    );
  }

  /** セッションの表示領域の文字。空白と折り返しを除く。 */
  async output(name) {
    return strip((await this.rows(name)).join(""));
  }

  async state(name) {
    return this.browser.execute(
      (name) =>
        [...document.querySelectorAll(".pane")].find(
          (item) => item.offsetParent !== null && item.getAttribute("aria-label") === name,
        )?.querySelector(".pane-h .st")?.textContent ?? "",
      name,
    );
  }

  /** 入力欄が出るまで待つ。フォルダの信頼を尋ねられたときは、答えずに全体を止める。 */
  async ready(name) {
    let trust = false;
    await this.until(`${name} の入力欄`, async () => {
      const rows = await this.rows(name);
      const text = strip(rows.join(""));
      trust = TRUST.test(text);
      return trust || (REAL ? hasInput(rows) : /(開始|再開|分岐):/.test(text));
    }, 40_000);
    if (REAL && !trust) {
      await this.browser.pause(1500);
      trust = TRUST.test(await this.output(name));
    }
    if (trust) throw new Stop("フォルダの信頼の確認が表示された");
  }

  /** 表示中のセッションを選び、文を入れて送信する。 */
  async send(name, text) {
    await this.focus(name);
    await this.browser.keys([...text]);
    await this.until("入力した文字の表示", async () => (await this.output(name)).includes(strip(text)));
    // 続けて届いた改行は、貼り付けとして扱われる
    await this.browser.pause(REAL ? 500 : 50);
    await this.browser.keys("Enter");
  }

  async focus(name) {
    const area = await this.browser.execute(
      (name) =>
        [...document.querySelectorAll(".pane")]
          .find((item) => item.offsetParent !== null && item.getAttribute("aria-label") === name)
          ?.querySelector(".screen") ?? null,
      name,
    );
    check(area !== null, `表示されていない: ${name}`);
    await (await this.browser.$(area)).click();
  }

  /** 指示を送り、応答が終わるまで待つ。 */
  async ask(name, text) {
    await this.send(name, text);
    if (REAL) await this.until("実行中", async () => (await this.state(name)) === "実行中");
    else await this.until("応答", async () => (await this.output(name)).includes(`受信:${strip(text)}`));
    await this.until("完了", async () => (await this.state(name)) === "完了", 90_000);
  }

  /** 数字を伝える。 */
  async tell(name, number) {
    await this.ask(name, say(`合言葉の数字は${number}です。「了解」とだけ答えて。道具は使わない。`, `数字${number}`));
  }

  /** 伝えた数字に1を足した数を尋ね、画面に初めて出ることを確かめる。 */
  async recall(name, number) {
    const answer = String(number + 1);
    const text = say("先ほど伝えた合言葉の数字に1を足した数だけを答えて。道具は使わない。", "続き");
    check(!(await this.output(name)).includes(answer), "質問の前に、答えの数が画面にある");
    await this.ask(name, text);
    // 代役は考えて答えないため、質問が届いたことだけを確かめる
    // 状態の知らせは、応答の文字の表示より先に届くことがある
    if (REAL) await this.until(`答えの数 ${answer} の表示`, async () => (await this.output(name)).includes(answer));
    return REAL ? `伝えた数 ${number}、回答 ${answer}` : "質問の送信まで";
  }

  /** セッション開始画面で、フォルダを選んだ状態にする。Windows の画面は操作できないため、選んだ結果だけを差し替える。 */
  async choose(folder) {
    await this.click(".sub > .btn");
    await this.until("セッション開始画面", async () => (await this.texts(".start h1")).length === 1);
    await this.browser.execute((path) => {
      window.originalFetch ??= window.fetch;
      window.fetch = (input, init) =>
        String(input).endsWith("/pick_folder")
          ? Promise.resolve(Response.json({ path }, { headers: { "Tauri-Response": "ok" } }))
          : window.originalFetch(input, init);
    }, folder);
    await this.click(".pick .btn");
    await this.until("フォルダの確認", async () => (await this.texts(".start .msg"))[0] === "開始できます。");
  }

  /** 新しいセッションを開始し、付いた名前を返す。 */
  async start(folder) {
    spend(1, "開始");
    await this.choose(folder);
    await this.click(".go .btn.primary");
    await this.until("メイン画面", async () => (await this.texts(".start h1")).length === 0);
    const name = await this.selected();
    await this.ready(name);
    return name;
  }

  /** 選択中のセッションの名前。 */
  async selected() {
    return (await this.texts('.stab[aria-selected="true"] .n'))[0];
  }

  /** アプリの終了のボタンで終える。 */
  async exit() {
    await this.click('[aria-label="アプリの終了"]');
    await this.browser.pause(500);
    if ((await this.texts(".dlg h2").catch(() => [])).length > 0) await this.click(".dlg .btn.stop");
    for (let i = 0; i < 100 && running("ccterminal.exe").length > 0; i++) await new Promise((next) => setTimeout(next, 100));
    const left = running("ccterminal.exe").length;
    await this.stop();
    check(left === 0, "アプリの終了のボタンで終わらない");
  }

  async stop() {
    apps.delete(this.app);
    await this.app.stop();
  }
}

// ── Windows Terminal ──

/** 応答の完了の知らせを受け取る。`file` は、起動のときに渡す設定。普段の設定は変えない。 */
export async function receiver(folder) {
  const done = new Set();
  const failed = new Set();
  const server = createServer((request, response) => {
    let body = "";
    request.on("data", (part) => (body += part));
    request.on("end", () => {
      const event = JSON.parse(body);
      (event.hook_event_name === "Stop" ? done : failed).add(event.session_id);
      response.setHeader("content-type", "application/json");
      response.end("{}");
    });
  });
  await new Promise((next) => server.listen(0, "127.0.0.1", next));
  const hooks = [{ hooks: [{ type: "http", url: `http://127.0.0.1:${server.address().port}/`, timeout: 5 }] }];
  const file = join(folder, "terminal-settings.json");
  const env = { CLAUDE_CODE_DISABLE_AUTO_MEMORY: "1" };
  writeFileSync(file, JSON.stringify({ env, hooks: { Stop: hooks, StopFailure: hooks } }));
  return { done, failed, file, close: () => server.close() };
}

/** Windows Terminal の新しいウィンドウで、タブごとに CLI を起動する。空白を含む引数は使えない。 */
export async function openTerminal(home, folder, tabs) {
  if (running("WindowsTerminal.exe").length > 0) throw new Stop("ほかの Windows Terminal が動いている");
  const claude = join(REAL ? process.env.USERPROFILE : home.root, ".local", "bin", "claude.exe");
  // Windows Terminal は環境変数を引き継がないことがあるため、代役の置き場所は起動の中で渡す
  const head = REAL ? `"${claude}"` : `cmd /c set "FAKE_CLAUDE_DIR=${home.claude}"&& "${claude}"`;
  const line = tabs.map((args) => `new-tab -d "${folder}" ${head} ${args.join(" ")}`).join(" ; ");
  const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !/^(CLAUDE|ANTHROPIC)/i.test(name)));
  spawn("cmd.exe", ["/d", "/s", "/c", `"wt.exe -w new ${line.replaceAll("&&", "^&^&")}"`], {
    ...{ env, stdio: "ignore", windowsHide: true, windowsVerbatimArguments: true },
  });
  for (let i = 0; i < 100; i++) {
    const [pid] = running("WindowsTerminal.exe");
    if (pid !== undefined) return pid;
    await new Promise((next) => setTimeout(next, 100));
  }
  throw new Error("Windows Terminal が起動しない");
}

/** この試験で起動した Windows Terminal と、その中のプログラムだけを終える。 */
export async function closeTerminal(pid) {
  // 親と同時に終わった子があると失敗と扱われるため、終わったかどうかは一覧で確かめる
  await new Promise((done) => {
    spawn("taskkill", ["/PID", String(pid), "/T", "/F"], { stdio: "ignore", windowsHide: true }).once("exit", done);
  });
  for (let i = 0; i < 50 && running("WindowsTerminal.exe").includes(pid); i++) await new Promise((next) => setTimeout(next, 100));
  if (running("WindowsTerminal.exe").includes(pid)) throw new Stop("Windows Terminal を終えられない");
}
