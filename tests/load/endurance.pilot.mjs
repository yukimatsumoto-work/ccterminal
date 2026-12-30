// 完成試験 TP-05: 16セッションの同時の長い処理と、数時間の連続使用。実物の起動は16回（`COUNT=1` は1回）。
//
// 既定は代役での通し確認で、`CLI=real` のときだけ実物を起動する。同じ16のセッションに、指示を繰り返し送る。
// - COUNT: セッションの数。既定16。1のときは、長い処理を2回行い、続く時間と、間に置いた後の状態を測るだけの試し
// - STEP: 段の間隔（分）。既定30
// - LONG: 代役が出力し続ける秒数。最初の長い処理に使い、2回目からは LONG_NEXT（既定は同じ）
// - TOGETHER: すべてが同時に「実行中」である時間の下限（秒）。既定60
import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import * as kit from "../e2e/pilot-kit.mjs";

const { check, REAL, running, Screen, Stop, testCase } = kit;
const FOLDER = kit.FOLDERS[1];
const number = (name, value) => Number(process.env[name] ?? value);
const COUNT = number("COUNT", 16);
const STEP = number("STEP", 30) * 60_000;
const LONG = number("LONG", 300);
const LONG_NEXT = number("LONG_NEXT", LONG);
const TOGETHER = number("TOGETHER", 60);
/** 開始からの段の並び。`long` は全件に長い処理、`short` は4件に短い指示と、分割と境界の移動。 */
const STAGES = COUNT === 1 ? ["long", "long"] : ["long", "short", "short", "long", "short", "short", "long"];
const LIMIT = 15 * 60_000;
const wait = (ms) => new Promise((next) => setTimeout(next, ms));

// ── 結果 ──
const CASES = {
  "TC-L01": "長い処理の間、すべてのセッションが同時に実行中",
  "TC-L02": "同時の実行中に、文字入力、タブの切り替え、状態の色が正常",
  "TC-L03": "最後まで、すべてのセッションが動作し応答",
  "TC-L04": "分割と境界の移動の後、見出しの重複がなく、最後の行まで表示",
};
const notes = Object.fromEntries(Object.keys(CASES).map((tc) => [tc, []]));
const faults = Object.fromEntries(Object.keys(CASES).map((tc) => [tc, []]));

/** 残りの段へ進まない理由。許可待ちや異常のセッションに、次の指示を送らないため。 */
let halted = null;

/** 1つの確認。不合格でも結果を残す。動作と応答（TC-L03）の不合格は、次の段へ進まない。 */
async function verify(tc, label, run) {
  try {
    const note = await screen.step(tc, notes[tc].length + faults[tc].length + 1, label, run);
    notes[tc].push(`${label}: ${note}`);
    console.log(`-- ${tc} ${label}: ${note}`);
  } catch (error) {
    if (error instanceof Stop) throw error;
    faults[tc].push(`${label}: ${error.message.split("\n")[0]}`);
    console.log(`-- ${tc} ${label} 不合格: ${error.message}`);
    if (tc === "TC-L03") halted ??= label;
  }
}

// ── 画面 ──
let screen;
let root;
const names = [];

async function select(name) {
  await screen.click(".stab .n", name);
  await screen.until(`${name} の表示`, async () => (await screen.texts(".pane-h")).some((text) => text.includes(name)));
}

/** 下段のタブの、状態の名前と色。 */
const marks = () =>
  screen.browser.execute(() =>
    [...document.querySelectorAll(".stab")].map((tab) => {
      const mark = tab.querySelector(".mark");
      return { name: tab.querySelector(".n").textContent, state: mark.getAttribute("aria-label"), color: getComputedStyle(mark).backgroundColor };
    }),
  );

/** 状態ごとの件数を、0.5秒ごとに画面の側で記録し始める。 */
const watch = () =>
  screen.browser.execute(() => {
    clearInterval(window.stateTimer);
    window.stateLog = [];
    window.stateTimer = setInterval(() => {
      const states = [...document.querySelectorAll(".stab .mark")].map((mark) => mark.getAttribute("aria-label"));
      window.stateLog.push([Date.now(), states.filter((state) => state === "実行中").length]);
    }, 500);
  });

/** すべてが同時に実行中だった、最も長い時間（秒）と、記録の間隔の最大（秒）。 */
async function together() {
  const log = await screen.browser.execute(() => window.stateLog);
  let [best, start, most, gap] = [0, null, 0, 0];
  for (const [at, [time, count]] of log.entries()) {
    if (at > 0) gap = Math.max(gap, time - log[at - 1][0]);
    most = Math.max(most, count);
    start = count === COUNT ? (start ?? time) : null;
    if (start !== null) best = Math.max(best, time - start);
  }
  return { seconds: Math.round(best / 1000), most, gap: gap / 1000 };
}

/** 画面のプログラムの専有メモリと、動いているセッションの数。値は記録だけで、合否に使わない。 */
function memory(label) {
  kit.checkMemory();
  const script = join(import.meta.dirname, "private-bytes.ps1");
  const args = ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script, "-Root", String(root)];
  const found = JSON.parse(execFileSync("powershell", args, { encoding: "utf8" }));
  kit.measure(`メモリ ${label}`, found.mb, `MB セッション${found.sessions} ${JSON.stringify(found.detail)}`);
  if (found.sessions === COUNT) return;
  faults["TC-L03"].push(`${label}: 動いているセッションが${found.sessions}`);
  halted ??= label;
}

// ── 長い処理 ──
/** 応答の最後に書く数。指示の文には出てこない。 */
const answer = (round, at) => 3000 + round * 1000 + at * 7 + 300;
/** 回ごとの題材。同じ題材では、前の答えを参照した短い応答になりうる。 */
const SUBJECTS = ["港町", "山あいの村", "離島の町"];
const question = (round, at, seconds) =>
  kit.say(
    `架空の${SUBJECTS[round - 1]}の歴史を、第1章から第90章まで、各章300字以上で続けて書いて。道具は使わず、途中で確認しない。最後の行に、${answer(round, at) - 300}と300を足した数だけを書いて。`,
    `stream ${seconds}`,
  );

/** すべてが実行中の間の操作。前後で全件が実行中のときだけ、有効とみなす。 */
const operate = (round) =>
  verify("TC-L02", `${round}回目の操作`, async () => {
    const busy = async (when) => {
      const list = await marks();
      const others = list.filter(({ state }) => state !== "実行中");
      check(others.length === 0, `${when}に実行中でない: ${others.map(({ name, state }) => `${name}=${state}`).join("、")}`);
      const colors = new Set(list.map(({ color }) => color));
      check(colors.size === 1, `実行中の色が${colors.size}種類`);
      return [...colors][0];
    };
    const color = await busy("操作の前");
    const switches = [];
    for (const name of names) {
      const start = performance.now();
      await select(name);
      switches.push(performance.now() - start);
      check((await screen.state(name)) === "実行中", `${name} の見出しが実行中でない`);
    }
    const typed = [];
    for (const name of [names[0], names[COUNT >> 1], names[COUNT - 1]]) {
      const text = `入力${round}確認`;
      await select(name);
      await screen.focus(name);
      const start = performance.now();
      await screen.browser.keys([...text]);
      await screen.until(`${name} の入力した文字`, async () => (await screen.output(name)).includes(text));
      typed.push(performance.now() - start);
      await screen.browser.keys(Array.from(text, () => "Backspace"));
      await screen.until(`${name} の入力の取り消し`, async () => !(await screen.output(name)).includes(text));
    }
    await select(names[0]);
    const before = await screen.output(names[0]);
    await screen.until("出力の続き", async () => (await screen.output(names[0])) !== before, 30_000);
    check((await busy("操作の後")) === color, "操作の前後で色が違う");
    const list = (values) => values.map(Math.round).join("、");
    return `切り替え ${list(switches)} ミリ秒、文字入力 ${list(typed)} ミリ秒、実行中の色 ${color}`;
  });

async function long(round, label, last) {
  await watch();
  const start = Date.now();
  await verify("TC-L03", `${label} 長い処理の指示`, async () => {
    for (const [at, name] of names.entries()) {
      await select(name);
      await screen.send(name, question(round, at, round === 1 ? LONG : LONG_NEXT));
      await screen.until(`${name} の実行中`, async () => (await screen.state(name)) === "実行中");
    }
    return `${names.length}件に${Math.round((Date.now() - start) / 1000)}秒で送信`;
  });
  if (COUNT > 1) await operate(round);

  let list;
  while ((list = await marks()).some(({ state }) => state === "実行中") && Date.now() - start < LIMIT) await wait(1000);
  kit.measure(`${label} 長い処理の終わりまで`, Math.round((Date.now() - start) / 1000), "秒");
  await verify("TC-L01", `${label} 同時の実行中`, async () => {
    const { seconds, most, gap } = await together();
    const note = `${COUNT}件が同時に${seconds}秒（最大${most}件、記録の間隔は最大${gap}秒）`;
    check(COUNT === 1 || (seconds >= TOGETHER && gap < 5), note);
    return note;
  });
  await verify("TC-L03", `${label} 長い処理の応答`, async () => {
    const others = list.filter(({ state }) => state !== "完了");
    check(others.length === 0, `完了でない: ${others.map(({ name, state }) => `${name}=${state}`).join("、")}`);
    const missing = [];
    for (const [at, name] of names.entries()) {
      await select(name);
      const text = REAL ? String(answer(round, at)) : "出力の終わり";
      const shown = await screen.until(name, async () => (await screen.output(name)).includes(text), 5000).catch(() => false);
      if (!shown) missing.push(name);
    }
    const note = `${names.length}件中${names.length - missing.length}件で、最後の行まで表示`;
    // 途中の回は、文章の途中で終わることもあるため、記録だけにする
    check(!last || missing.length === 0, `${note}（なし: ${missing.join("、")}）`);
    return note;
  });
}

// ── 短い指示と、分割 ──
const HEAD = REAL ? /Claude\s*Code\s*v\d/g : /開始:/g;
const areas = () =>
  screen.browser.execute(() =>
    [...document.querySelectorAll(".pane")]
      .filter((pane) => pane.offsetParent !== null)
      .map((pane) => {
        const box = pane.querySelector(".screen").getBoundingClientRect();
        const rows = pane.querySelector(".xterm-rows");
        const bar = pane.querySelector(".xterm-scrollable-element > .scrollbar.vertical");
        const slider = bar?.querySelector(".slider");
        return {
          name: pane.getAttribute("aria-label"),
          width: Math.round(box.width),
          height: Math.round(box.height),
          room: Math.round(box.bottom - rows.getBoundingClientRect().bottom),
          below: slider ? Math.round(bar.offsetHeight - slider.offsetTop - slider.offsetHeight) : 0,
          text: [...rows.children].map((row) => row.textContent.trimEnd()),
        };
      }),
  );

/** 見出しが重複せず、最後の行まで見えること。 */
async function look(when) {
  await wait(REAL ? 2000 : 500);
  const list = await areas();
  check(list.length === 4, `${when}の表示が${list.length}つ`);
  for (const { name, room, below, text } of list) {
    const heads = (text.join("\n").match(HEAD) ?? []).length;
    const input = text.some((row) => (REAL ? /^\s*[❯>]/.test(row) : row.trim() !== ""));
    const note = `${when}の${name}: 見出し${heads}、入力欄${input ? "あり" : "なし"}、余り${room}、下端まで${below}`;
    check(heads <= 1 && input && room >= 0 && below <= 1, note);
  }
  return list;
}

async function drag(selector, from, by) {
  const line = await screen.find(selector);
  const move = screen.browser.action("pointer").move({ origin: line, ...from }).down();
  await move.move({ origin: "pointer", ...by, duration: 200 }).up().perform();
}

/** 1つの表示に戻す。セッションは動いたまま。 */
async function single() {
  for (const { name } of (await areas()).slice(1)) await screen.click(`[aria-label="${name}の分割解除"]`);
  await screen.until("1つの表示", async () => (await areas()).length === 1);
}

async function short(stage, label) {
  const picked = names.slice(((stage - 1) * 4) % COUNT).slice(0, 4);
  await verify("TC-L03", `${label} 短い指示`, async () => {
    for (const [at, name] of picked.entries()) {
      await select(name);
      const base = 1000 + stage * 100 + at;
      await screen.ask(name, kit.say(`${base}と300を足した数だけを答えて。道具は使わない。`, `確認${base}`));
      if (REAL) check((await screen.output(name)).includes(String(base + 300)), `${name} の答えがない`);
    }
    return `${picked.join("、")} が応答`;
  });
  await verify("TC-L04", `${label} 分割と境界の移動`, async () => {
    await select(picked[0]);
    for (let i = 0; i < 3; i++) {
      await screen.click(".sub .right .btn", "分割追加");
      await wait(REAL ? 1500 : 300);
    }
    await look("分割の後");
    await drag(".div.v", { x: 0, y: -120 }, { x: -150, y: 0 });
    await drag(".div.h", { x: -120, y: 0 }, { x: 0, y: 80 });
    const before = await look("縮めた後");
    await drag(".div.v", { x: 0, y: -120 }, { x: 300, y: 0 });
    await drag(".div.h", { x: -120, y: 0 }, { x: 0, y: -160 });
    const after = await look("広げた後");
    const same = after.filter((area, at) => area.width === before[at].width || area.height === before[at].height);
    check(same.length === 0, `大きさが変わらない: ${same.map(({ name }) => name).join("、")}`);
    // 境界の位置は次の分割にも残るため、元に戻す
    await drag(".div.v", { x: 0, y: -120 }, { x: -150, y: 0 });
    await drag(".div.h", { x: -120, y: 0 }, { x: 0, y: 80 });
    await look("戻した後");
    return `${after.map(({ name }) => name).join("、")} の見出しは1回以下で、最後の行まで表示`;
  });
  await single();
}

mkdirSync(FOLDER, { recursive: true });
kit.plan(COUNT);
await kit.procedure(async () => {
  screen = await Screen.open(kit.createUser());
  [root] = running("ccterminal.exe");
  try {
    for (let i = 0; i < COUNT; i++) names.push(await screen.start(FOLDER));
    // 開始したセッションは、4つまで並んで表示される
    await single();
    memory("開始の後");
    const start = Date.now();
    const rounds = STAGES.filter((kind) => kind === "long").length;
    let [round, shorts] = [0, 0];
    for (const [stage, kind] of STAGES.entries()) {
      await wait(Math.max(0, start + stage * STEP - Date.now()));
      const label = `${Math.round((Date.now() - start) / 60_000)}分`;
      console.log(`-- 段 ${stage + 1}/${STAGES.length} ${kind} ${new Date().toISOString()}`);
      if (stage > 0) {
        const states = (await marks()).map(({ state }) => state);
        const counts = [...new Set(states)].map((state) => `${state}${states.filter((other) => other === state).length}件`);
        kit.measure(`${label} 放置の後の状態`, counts.join("、"), "");
      }
      if (kind === "long") await long(++round, label, round === rounds);
      else await short(++shorts, label);
      memory(`${label}の段の後`);
      if (halted) {
        kit.measure("途中で終えた段", `${stage + 1}/${STAGES.length}`, halted);
        break;
      }
    }
    kit.measure("連続使用の時間", ((Date.now() - start) / 60_000).toFixed(1), "分");
  } finally {
    await screen.exit().catch(() => screen.stop());
  }
  for (const [tc, expected] of Object.entries(CASES)) {
    if (notes[tc].length + faults[tc].length === 0) continue;
    await testCase(tc, expected, async () => {
      check(faults[tc].length === 0, faults[tc].join(" / "));
      return notes[tc].join(" / ");
    });
  }
});
