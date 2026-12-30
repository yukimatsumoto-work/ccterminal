// 完成試験 TP-02: 一連の操作（US-W02、W04〜W07、W09、W10、C03）。実物の起動は15回。
//
// 既定は代役での通し確認で、`CLI=real` のときだけ実物を起動する。
// フォルダの信頼を尋ねられたときは答えずに止まり、操作の許可は取り消す。
import { execFileSync } from "node:child_process";
import { randomInt, randomUUID } from "node:crypto";
import { mkdirSync, unlinkSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import * as kit from "./pilot-kit.mjs";

const { check, FOLDERS, REAL, Screen, spend, Stop, testCase } = kit;
const [FIRST, SECOND] = FOLDERS;
const MARK = `試験${Date.now()}`;
const wait = (ms) => new Promise((next) => setTimeout(next, ms));
/** 画面に偶然は出にくい、4桁の数。 */
const secret = () => randomInt(3001, 8998);

const home = kit.createUser();
let screen;
let first = [];
let second = [];

const tabs = () => screen.texts(".stab .n");
const project = (folder) => screen.click(".ptab .n", basename(folder));

async function select(name) {
  await screen.click(".stab .n", name);
  await screen.until(`${name} の表示`, async () => (await screen.texts(".pane-h")).some((text) => text.includes(name)));
}

/** 上段と下段のタブの、状態の色と記号。一度に読み取り、時点をそろえる。 */
const marks = () =>
  screen.browser.execute(() => {
    const read = (tab) => {
      const mark = tab.querySelector(".mark");
      const color = getComputedStyle(mark).backgroundColor;
      return { name: tab.querySelector(".n").textContent, state: mark.getAttribute("aria-label"), sign: mark.textContent, color };
    };
    const shown = (query) => [...document.querySelectorAll(query)].filter((tab) => tab.offsetParent !== null).map(read);
    return { projects: shown(".ptab"), sessions: shown(".stab") };
  });

/** 表示領域ごとの位置と大きさ。画面の左上から右下の順。 */
const areas = () =>
  screen.browser.execute(() =>
    [...document.querySelectorAll(".pane")]
      .filter((pane) => pane.offsetParent !== null)
      .map((pane) => {
        const { width, height } = pane.querySelector(".screen").getBoundingClientRect();
        const { left, top } = pane.getBoundingClientRect();
        const rows = [...pane.querySelectorAll(".xterm-rows > div")].map((row) => row.textContent.trim());
        // 実物は、入力欄の上下に端から端までの線を引く
        const line = rows.findLast((row) => /^─{10,}/.test(row)) ?? "";
        return { name: pane.getAttribute("aria-label"), left, top, width, height, line: (line.match(/─/g) ?? []).length };
      })
      .sort((a, b) => a.top - b.top || a.left - b.left),
  );

/** 表示領域ごとの幅と、1行の文字数。 */
async function columns() {
  const list = await areas();
  if (REAL) {
    check(list.every((area) => area.line > 0), "入力欄の線が見つからず、折り返しの幅を測れない（試験側の問題の可能性）");
    return list.map((area) => ({ ...area, columns: area.line }));
  }
  const found = [];
  for (const area of list) {
    const read = async () => [...(await screen.output(area.name)).matchAll(/大きさ:(\d+)x/g)];
    const before = (await read()).length;
    await screen.send(area.name, "size");
    const latest = await screen.until("大きさ", async () => {
      const all = await read();
      return all.length > before && all.at(-1)[1];
    });
    found.push({ ...area, columns: Number(latest) });
  }
  return found;
}

async function drag(selector, from, by) {
  const line = await screen.find(selector);
  await screen.browser
    .action("pointer")
    .move({ origin: line, ...from })
    .down()
    .move({ origin: "pointer", ...by, duration: 200 })
    .up()
    .perform();
  await wait(REAL ? 2000 : 500);
}

/** 一覧の行。名前などの文字と、日時。 */
const rows = () =>
  screen.browser.execute(() =>
    [...document.querySelectorAll(".clist .cr")].map((row) => [...row.children].map((cell) => cell.textContent)),
  );

/** 日時が新しい順に並び、書式のとおりかどうか。 */
function newestFirst(list) {
  const times = list.map((row) => /前（(\d+)\/(\d+) (\d+):(\d+)）$/.exec(row.at(-1))?.slice(1).map(Number));
  check(times.every(Boolean), "日時の書式が違う");
  // 年は表示されないため、今より先の月日は前の年とみなす
  const now = new Date();
  const values = times.map(([month, day, hour, minute]) => {
    const at = new Date(now.getFullYear(), month - 1, day, hour, minute);
    if (at > now) at.setFullYear(now.getFullYear() - 1);
    return at.getTime();
  });
  return values.every((value, at) => at === 0 || values[at - 1] >= value);
}

/** 再開したセッションの名前。 */
async function reopened() {
  await screen.until("メイン画面", async () => (await screen.texts(".start h1")).length === 0);
  const name = await screen.selected();
  await screen.ready(name);
  return name;
}

/** 画面の中の変化までの時間。操作の道具の遅れを含めないため、画面の中で測る。 */
async function timed(name, selector, text, act) {
  await screen.browser.execute(
    (name, selector, text) => {
      const pane = [...document.querySelectorAll(".pane")].find(
        (item) => item.offsetParent !== null && item.getAttribute("aria-label") === name,
      );
      const target = pane.querySelector(selector);
      const count = () => target.textContent.split(text).length;
      const before = count();
      window.elapsed = null;
      let start = null;
      window.addEventListener("keydown", () => (start = performance.now()), { once: true, capture: true });
      const watch = new MutationObserver(() => {
        if (start === null || count() <= before) return;
        window.elapsed = performance.now() - start;
        watch.disconnect();
      });
      watch.observe(pane, { subtree: true, childList: true, characterData: true });
    },
    ...[name, selector, text],
  );
  await act();
  return screen.until("変化", () => screen.browser.execute(() => window.elapsed), 30_000);
}

async function typing(name, label) {
  const times = [];
  for (let i = 0; i < 5; i++) {
    times.push(await timed(name, ".xterm-rows", "z", () => screen.browser.keys("z")));
    await screen.browser.keys("Backspace");
    await wait(200);
  }
  kit.measure(label, Math.round(times.sort((a, b) => a - b)[2]), "ミリ秒（5回の中央値）");
}

async function speeds() {
  const [name, other] = first;
  await select(name);
  await screen.focus(name);
  await typing(name, "文字入力の表示");
  const switches = [];
  for (const target of [other, name, other, name, other]) {
    const time = await screen.browser.execute((target) => {
      const tab = [...document.querySelectorAll(".stab")].find((item) => item.querySelector(".n").textContent === target);
      const start = performance.now();
      tab.click();
      return new Promise((done) => {
        requestAnimationFrame(() => requestAnimationFrame(() => done(performance.now() - start)));
      });
    }, target);
    switches.push(time);
    await wait(200);
  }
  kit.measure("タブの切り替え", Math.round(switches.sort((a, b) => a - b)[2]), "ミリ秒（5回の中央値）");
}

kit.plan(15);
await kit.procedure(async () => {
  // 許可を必ず尋ねる設定を、試験用のフォルダだけに置く
  mkdirSync(join(FIRST, ".claude"), { recursive: true });
  mkdirSync(SECOND, { recursive: true });
  const permissions = { ask: ["Write", "Edit", "Bash", "PowerShell"] };
  writeFileSync(join(FIRST, ".claude", "settings.json"), JSON.stringify({ permissions }));
  kit.leave("試験用フォルダの .claude/settings.json（許可を必ず尋ねる設定）");
  screen = await Screen.open(home);
  let tc = "TC-W04";
  await testCase(tc, "2段のタブの切り替え、名前と順番の変更", async () => {
    await screen.step(tc, 1, "2つのプロジェクトに2つずつ開始", async () => {
      for (let i = 0; i < 2; i++) first.push(await screen.start(FIRST));
      check((await tabs()).join() === "セッション 1,セッション 2", `名前の初期値: ${await tabs()}`);
      for (let i = 0; i < 2; i++) second.push(await screen.start(SECOND));
      const names = await screen.texts(".ptab .n");
      check(names.join() === FOLDERS.map((folder) => basename(folder)).join(), `上段の名前: ${names}`);
      check((await tabs()).join() === "セッション 1,セッション 2", `名前の初期値: ${await tabs()}`);
    });
    // どちらのプロジェクトのタブかを見分けるため、先に片方の名前を変える
    await screen.step(tc, 3, "名前と順番の変更", async () => {
      await project(FIRST);
      await (await screen.find(".stab .n", first[1])).doubleClick();
      await screen.find('[aria-label="新しい名前"]');
      // 欄を開いた時点で、元の名前が選択されている
      await screen.browser.keys([..."棚卸し", "Enter"]);
      first[1] = "棚卸し";
      await screen.until("変更した名前", async () => (await tabs()).includes("棚卸し"));
      const all = await screen.browser.$$(".stab");
      await all[1].dragAndDrop(all[0]);
      first.reverse();
      await screen.until("変更した順番", async () => (await tabs()).join() === first.join());
    });
    await screen.step(tc, 2, "上段の切り替え", async () => {
      await project(SECOND);
      await screen.until("2つ目のプロジェクトの下段", async () => (await tabs()).join() === second.join());
      await project(FIRST);
      await screen.until("1つ目のプロジェクトの下段", async () => (await tabs()).join() === first.join());
    });
    return `下段: ${first.join("、")} ⇔ ${second.join("、")}`;
  });
  if (first.length < 2 || second.length < 2) throw new Stop("セッションを開始できないため、続けられない");

  tc = "TC-W02";
  await testCase(tc, "送った日本語が欠けずに表示され、応答も表示", async () => {
    const text = "備品の貸出は、本日17時までです。";
    return screen.step(tc, 1, "日本語の指示の送信", async () => {
      await select(first[0]);
      await screen.ask(first[0], kit.say(`次の文をそのまま返して。道具は使わない。「${text}」`, text));
      // 状態の知らせは、応答の文字の表示より先に届くことがある
      const count = await screen.until("送った文と応答の両方の表示", async () => {
        const found = (await screen.output(first[0])).split(text).length - 1;
        return found >= 2 && found;
      });
      return `送った文と応答の両方に、同じ文を表示（${count}回）`;
    });
  });
  await speeds();

  tc = "TC-W05";
  await testCase(tc, "下段は各状態、上段は入力待ちの色と記号", async () => {
    const [asking, working] = first;
    const found = await screen.step(tc, 1, "許可待ちと実行中の表示", async () => {
      await select(asking);
      await screen.send(asking, kit.say("「試験.txt」という空のファイルを作って。", "ask"));
      await screen.until("入力待ち", async () => (await screen.state(asking)) === "入力待ち", 60_000);
      await select(working);
      const text = kit.say("1から300までの数字を、1行に1つずつ書いて。道具は使わない。", "work");
      const time = await timed(working, ".st", "実行中", () => screen.send(working, text));
      kit.measure("最初のキーから実行中の色まで（文の入力の時間を含む）", Math.round(time), "ミリ秒");
      const shown = await marks();
      const of = (name) => shown.sessions.find((tab) => tab.name === name);
      check(of(asking).state === "入力待ち" && of(working).state === "実行中", JSON.stringify(shown.sessions));
      const parent = shown.projects.find((tab) => tab.name === basename(FIRST));
      for (const key of ["state", "sign", "color"]) {
        check(parent[key] === of(asking)[key], `上段の${key}: ${parent[key]}`);
        check(of(asking)[key] !== of(working)[key], `2つの状態の${key}が同じ`);
      }
      return `上段 ${parent.sign} ${parent.state}、下段 ${of(asking).sign} ${of(asking).state} と ${of(working).sign} ${of(working).state}`;
    });
    // 作業を止め、許可は取り消す
    for (const name of [working, asking]) {
      await select(name);
      await screen.focus(name);
      await screen.browser.keys("Escape");
      await screen.until("中断", async () => (await screen.state(name)) === "完了", 30_000);
    }
    return found;
  });

  tc = "TC-W06";
  await testCase(tc, "4つを同時に表示し、境界の移動で大きさと折り返しが変化", async () => {
    await screen.step(tc, 1, "4分割", async () => {
      for (let i = 0; i < 2; i++) first.push(await screen.start(FIRST));
      for (let i = 0; i < 4 && (await areas()).length < 4; i++) {
        await screen.click(".sub .right .btn", "分割追加");
        await wait(REAL ? 1500 : 300);
      }
      check((await areas()).length === 4, `表示は${(await areas()).length}つ`);
    });
    return screen.step(tc, 2, "境界の移動", async () => {
      const before = await columns();
      // 境界の中央は2本の交点のため、外れた位置をつかむ
      await drag(".div.v", { x: 0, y: -120 }, { x: -150, y: 0 });
      await drag(".div.h", { x: -120, y: 0 }, { x: 0, y: 80 });
      const after = await columns();
      check(after.length === 4, `移動の後の表示は${after.length}つ`);
      const notes = after.map((area, at) => {
        const old = before[at];
        check(Math.abs(area.width - old.width) > 100 && Math.abs(area.height - old.height) > 50, `${area.name}の大きさが変わらない`);
        const gap = Math.abs(area.columns / old.columns - area.width / old.width);
        check(gap < 0.06, `${area.name}の折り返しが幅と合わない: ${old.columns}→${area.columns}文字`);
        return `幅${Math.round(old.width)}→${Math.round(area.width)}・${old.columns}→${area.columns}文字`;
      });
      return notes.join("、");
    });
  });

  tc = "TC-W07";
  await testCase(tc, "フォルダとファイルの名前の表示、増減の反映、隠しファイルの非表示", async () => {
    const [kept, hidden, added] = ["あり", "隠し", "追加"].map((kind) => `${MARK}_${kind}.txt`);
    const shown = (name) => async () => (await screen.texts(".tree [data-path]")).some((text) => text.includes(name));
    writeFileSync(join(FIRST, kept), "");
    writeFileSync(join(FIRST, hidden), "");
    execFileSync("attrib", ["+h", join(FIRST, hidden)]);
    try {
      await screen.step(tc, 1, "一覧の表示", async () => {
        await screen.click(".sub .right .btn[aria-pressed]");
        await screen.until("ファイルの名前", shown(kept));
        check(!(await shown(hidden)()) && !(await shown(".claude")()), "隠しファイルが表示されている");
      });
      await screen.step(tc, 2, "増減の反映", async () => {
        writeFileSync(join(FIRST, added), "");
        await screen.until("追加したファイル", shown(added));
        unlinkSync(join(FIRST, added));
        await screen.until("削除の反映", async () => !(await shown(added)()));
        check(await shown(kept)(), "残したファイルが消えた");
      });
    } finally {
      for (const name of [kept, hidden]) unlinkSync(join(FIRST, name));
    }
    await screen.click(".sub .right .btn[aria-pressed]");
    return "追加と削除を自動で反映。隠しファイルは非表示";
  });

  tc = "TC-W09";
  await testCase(tc, "閉じたセッションを新しい順に表示し、会話の続きから再開", async () => {
    const number = secret();
    const [told, other] = second;
    const close = async (name) => {
      const at = (await tabs()).indexOf(name);
      await (await screen.browser.$$(".stab .x"))[at].click();
      await screen.until(`${name} の終了`, async () => !(await screen.texts(".ptab .n")).includes(basename(SECOND)) || !(await tabs()).includes(name));
    };
    await screen.step(tc, 1, "閉じたセッションの一覧", async () => {
      await project(SECOND);
      await select(told);
      await screen.tell(told, number);
      await select(other);
      await screen.ask(other, kit.say("「はい」とだけ答えて。道具は使わない。", "はい"));
      // 会話の記録の書き込みを待つ
      await wait(REAL ? 3000 : 500);
      await close(other);
      await wait(1500);
      await close(told);
      await screen.click(".sub > .btn");
      const list = await screen.until("2件の一覧", async () => {
        const found = await rows();
        return found.length === 2 && found;
      });
      const names = list.map((row) => row.slice(0, 2).join("/")).join();
      check(names === [told, other].map((name) => `${basename(SECOND)}/${name}`).join(), `一覧: ${names}`);
      check(newestFirst(list), "新しい順でない");
    });
    return screen.step(tc, 2, "再開と質問", async () => {
      spend(1, "閉じたセッションの再開");
      await screen.click(".clist .cr:first-child");
      const name = await reopened();
      check(name === told, `再開した名前: ${name}`);
      return screen.recall(name, number);
    });
  });

  tc = "TC-W10";
  await testCase(tc, "フォルダの履歴を新しい順に表示し、会話の続きから再開", async () => {
    const number = secret();
    await outside(number);
    await screen.step(tc, 1, "履歴の表示", async () => {
      // 前の件が途中で終わっても、メイン画面から始める
      if ((await screen.texts(".start h1")).length > 0) await screen.click(".go .btn.plain");
      await screen.choose(SECOND);
      check((await screen.texts(".start h2"))[0] === "このフォルダの履歴", "履歴の見出しがない");
      const list = await screen.until("付けた名前", async () => {
        const found = await rows();
        return found.some(([name]) => name === MARK) && found;
      });
      check(list.filter(([name]) => name === MARK).length === 1, "同じ名前が複数ある");
      check(newestFirst(list), "新しい順でない");
      check(list[0][0] === MARK, `先頭: ${list[0][0]}`);
    });
    return screen.step(tc, 2, "再開と質問", async () => {
      spend(1, "履歴からの再開");
      await screen.click(".clist .cr span", MARK);
      const name = await reopened();
      check(name === MARK, `再開した名前: ${name}`);
      return screen.recall(name, number);
    });
  });

  tc = "TC-C03";
  await testCase(tc, "タブと分割の配置の復元と、会話の続きからの再開", async () => {
    const number = secret();
    const layout = async () => {
      const list = [];
      for (const folder of [SECOND, FIRST]) {
        await project(folder);
        await wait(500);
        const panes = (await areas()).map(({ line, ...area }) => area);
        list.push({ tabs: await tabs(), panes });
      }
      return { projects: await screen.texts(".ptab .n"), list };
    };
    let before;
    const after = await screen.step(tc, 1, "終了と開き直し", async () => {
      await project(FIRST);
      await screen.tell(first[0], number);
      await wait(REAL ? 3000 : 500);
      before = await layout();
      check(before.list[1].panes.length === 4, "終了前が4分割でない");
      await screen.exit();
      spend(6, "復元");
      // 開き直した画面を、同じ手順の画像に残す
      const { app, browser } = await Screen.open(home);
      Object.assign(screen, { app, browser });
      await screen.until("4つの表示", async () => (await areas()).length === 4);
      for (const { name } of await areas()) await screen.ready(name);
      return layout();
    });
    const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
    check(same(before.projects, after.projects), `上段: ${after.projects}`);
    for (const [at, old] of before.list.entries()) {
      const now = after.list[at];
      check(same(old.tabs, now.tabs), `下段: ${now.tabs}`);
      check(same(old.panes.map(({ name }) => name), now.panes.map(({ name }) => name)), "分割の並びが違う");
      for (const [i, area] of old.panes.entries()) {
        const gap = Math.max(...["left", "top", "width", "height"].map((key) => Math.abs(area[key] - now.panes[i][key])));
        check(gap <= 2, `${area.name}の位置か大きさが${gap}違う`);
      }
    }
    return screen.step(tc, 2, "会話の続きの質問", () => screen.recall(first[0], number));
  });

  if (!REAL) await heavy();
  await screen.exit();
});

/** アプリの外で、名前を付けた会話を作って終える。 */
async function outside(number) {
  spend(1, "アプリの外での会話");
  if (!REAL) {
    const id = randomUUID();
    const pid = await kit.openTerminal(home, SECOND, [["--session-id", id]]);
    await wait(2000);
    await kit.closeTerminal(pid);
    // 代役は名前の記録を書かないため、実物と同じ書式で用意する
    const place = join(home.claude, "projects", "other");
    mkdirSync(place, { recursive: true });
    const start = { type: "user", cwd: SECOND, entrypoint: "cli", timestamp: new Date().toISOString() };
    const list = [start, { type: "custom-title", customTitle: MARK }];
    writeFileSync(join(place, `${id}.jsonl`), list.map((row) => `${JSON.stringify(row)}\n`).join(""));
    return;
  }
  const answers = await kit.receiver(home.root);
  const text = `"合言葉の数字は${number}です。「了解」とだけ答えて。道具は使わない。"`;
  const pid = await kit.openTerminal(home, SECOND, [["--settings", `"${answers.file}"`, "--model", "haiku", "--name", MARK, text]]);
  try {
    for (let i = 0; i < 600 && answers.done.size === 0; i++) {
      if (answers.failed.size > 0) throw new Stop("アプリの外での会話が失敗した");
      await wait(100);
    }
    if (answers.done.size === 0) throw new Stop("アプリの外での会話が終わらない（フォルダの信頼の確認の可能性）");
    await wait(2000);
  } finally {
    answers.close();
    await kit.closeTerminal(pid);
  }
  await wait(1000);
}

/** 大量の出力の間の、別のセッションへの文字入力。出力の量をそろえるため、代役だけで測る。 */
async function heavy() {
  const [name, other] = first;
  await screen.send(name, "flood 60000");
  await screen.focus(other);
  await typing(other, "大量の出力の間の、文字入力の表示");
  kit.measure("測り終えた時点の、出力側の状態", await screen.state(name), "（実行中なら、出力の間に測定）");
  await screen.until("出力の終わり", async () => (await screen.state(name)) === "完了", 120_000);
}
