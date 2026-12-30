// 完成試験 TP-04: 16セッションの同時実行（US-W03、C01）。実物の起動は96回。
//
// ccterminal と Windows Terminal を交互に測る。すべての応答の完了から、SETTLE 秒（既定300）の後の値を使う。
// 既定は代役での通し確認で、`CLI=real` のときだけ実物を起動する。代役の値は、合否の材料にならない。
import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import * as kit from "../e2e/pilot-kit.mjs";

const { check, REAL, running, Screen, spend, Stop, testCase } = kit;
const FOLDER = kit.FOLDERS[1];
const COUNT = 16;
const ROUNDS = Number(process.env.ROUNDS ?? 3);
const SETTLE = Number(process.env.SETTLE ?? 300);
const wait = (seconds) => new Promise((next) => setTimeout(next, seconds * 1000));

/** 完了から決めた時間だけ待って測る。16のセッションがそろっていないときは、値を使わない。 */
async function memory(root, known) {
  await wait(SETTLE);
  kit.checkMemory();
  const script = join(import.meta.dirname, "private-bytes.ps1");
  const args = ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script, "-Root", String(root), "-Known", known.join()];
  const found = JSON.parse(execFileSync("powershell", args, { encoding: "utf8" }));
  check(found.sessions === COUNT, `動いているセッションが${found.sessions}`);
  return found;
}

/** ccterminal で16のセッションを動かして測る。`after` は、測った後の操作。 */
async function inApp(after = async () => {}) {
  const home = kit.createUser();
  const screen = await Screen.open(home);
  try {
    const [root] = running("ccterminal.exe");
    const names = [];
    for (let i = 0; i < COUNT; i++) {
      const name = await screen.start(FOLDER);
      names.push(name);
      await screen.ask(name, "1と返して");
    }
    const found = await memory(root, []);
    await after(screen, names);
    return found;
  } finally {
    await screen.exit().catch(() => screen.stop());
  }
}

async function inTerminal() {
  const home = kit.createUser();
  const known = running("OpenConsole.exe");
  spend(COUNT, "Windows Terminal での計測");
  const answers = await kit.receiver(home.root);
  const args = REAL
    ? () => ["--settings", `"${answers.file}"`, "--model", "haiku", "1と返して"]
    : () => ["--session-id", randomUUID()];
  const before = running("claude.exe").length;
  const root = await kit.openTerminal(home, FOLDER, Array.from({ length: COUNT }, args));
  try {
    const complete = () => (REAL ? answers.done.size : running("claude.exe").length - before) >= COUNT;
    for (let i = 0; i < 180 && !complete(); i++) {
      if (answers.failed.size > 0) throw new Stop("Windows Terminal での応答が失敗した");
      await wait(1);
    }
    if (!complete()) throw new Stop("Windows Terminal で、16の応答がそろわない");
    return await memory(root, known);
  } finally {
    answers.close();
    await kit.closeTerminal(root);
    await wait(3);
  }
}

/** すべてに指示を送ってから、順に切り替えて答えを確かめる。 */
const parallel = (screen, names) =>
  testCase("TC-W03", "16すべてが応答し、すべて表示可能", async () => {
    const question = (at) => kit.say(`${101 + at}と300を足した数だけを答えて。道具は使わない。`, `確認${101 + at}`);
    const show = async (name) => {
      await screen.click(".stab .n", name);
      await screen.until(`${name} の表示`, async () => (await screen.texts(".pane-h")).some((text) => text.includes(name)));
    };
    await screen.step("TC-W03", 1, "16すべてへの指示の送信", async () => {
      for (const [at, name] of names.entries()) {
        await show(name);
        await screen.send(name, question(at));
      }
    });
    return screen.step("TC-W03", 2, "16のタブの切り替え", async () => {
      for (const [at, name] of names.entries()) {
        await show(name);
        const answer = REAL ? String(401 + at) : `受信:${question(at)}`;
        await screen.until(`${name} の応答`, async () => (await screen.output(name)).includes(answer), 90_000);
        await screen.until(`${name} の完了`, async () => (await screen.state(name)) === "完了", 90_000);
      }
      return `${names.length}のセッションのすべてに、別々の答えを表示`;
    });
  });

const middle = (list) => [...list].sort((a, b) => a - b)[Math.floor(list.length / 2)];

mkdirSync(FOLDER, { recursive: true });
kit.plan(COUNT * 2 * ROUNDS);
await kit.procedure(async () => {
  const app = [];
  const terminal = [];
  for (let round = 1; round <= ROUNDS; round++) {
    for (const [name, list, run] of [
      ["ccterminal", app, () => inApp(round === 1 ? parallel : undefined)],
      ["Windows Terminal", terminal, inTerminal],
    ]) {
      const found = await run().catch((error) => {
        throw error instanceof Stop ? error : new Stop(`${name} の${round}回目: ${error.message}`);
      });
      list.push(found.mb);
      kit.measure(`${name} ${round}回目`, found.mb, `MB ${JSON.stringify(found.detail)}`);
    }
  }
  await testCase("TC-C01", "Windows Terminal の1.5倍以内", async () => {
    const [mine, theirs] = [middle(app), middle(terminal)];
    const note = `中央値 ${mine}MB / ${theirs}MB = ${(mine / theirs).toFixed(2)}倍（${app.join("、")} / ${terminal.join("、")}）`;
    check(mine / theirs <= 1.5, note);
    return note;
  });
});
