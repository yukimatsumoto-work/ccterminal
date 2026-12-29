import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import { createHome, type Home, launch, type Running } from "./driver";

let home: Home;
let app: Running;

const NAMES = ["画面修正", "データ整理", "テスト追加", "返却処理", "セッション 5"];

beforeAll(async () => {
  home = createHome();
  const path = join(home.root, "備品貸出ツール");
  mkdirSync(join(path, "src"), { recursive: true });
  writeFileSync(join(path, "README.md"), "");
  const ids = NAMES.map((_, at) => `0000000${at}-0000-4000-8000-000000000000`);
  const project = {
    path,
    name: "備品貸出ツール",
    sessions: NAMES.map((name, at) => ({ conversation_id: ids[at], name, has_conversation: false })),
    layout: { panes: ids.slice(0, 4), active: ids[0], col_ratio: 0.5, row_ratio: 0.5 },
  };
  mkdirSync(home.settings, { recursive: true });
  const settings = { version: 1, active_project: 0, projects: [project], closed_sessions: [] };
  writeFileSync(join(home.settings, "settings.json"), JSON.stringify(settings));
  app = await launch(home);
  await screen(".pane:nth-of-type(5) .xterm", () => true);
});

afterAll(async () => {
  await app?.stop();
  home.remove();
});

/** 画面の部品が条件を満たすまで待つ。 */
async function screen(selector: string, accept: (text: string) => boolean): Promise<void> {
  const read = () => app.browser.execute((query) => document.querySelector(query)?.textContent ?? null, selector);
  await app.browser.waitUntil(async () => {
    const text = await read();
    return text !== null && accept(text);
  }, { timeout: 15_000, interval: 100, timeoutMsg: `表示されない: ${selector}` });
}

const click = (selector: string) =>
  app.browser.execute((query) => document.querySelector<HTMLElement>(query)!.click(), selector);

/** 表示中の部品の、色と大きさ。 */
function styles(selectors: string[], names: string[]): Promise<Record<string, string[] | null>> {
  return app.browser.execute(
    (list, keys) =>
      Object.fromEntries(
        list.map((selector) => {
          const shown = [...document.querySelectorAll<HTMLElement>(selector)].find((item) => item.offsetParent !== null);
          return [selector, shown ? keys.map((key) => getComputedStyle(shown).getPropertyValue(key)) : null];
        }),
      ),
    selectors,
    names,
  );
}

/** 表示中の部品が、画面見本の色と大きさのとおりであることを確かめる。 */
async function matches(expected: Record<string, [string, string, string, string]>): Promise<void> {
  const hex = (color: string) => {
    const [red, green, blue, alpha] = color.match(/[\d.]+/g)!.map(Number);
    if (alpha === 0) return "―";
    return `#${[red, green, blue].map((value) => value!.toString(16).padStart(2, "0")).join("")}`;
  };
  const found = await styles(Object.keys(expected), ["color", "background-color", "font-size", "height"]);
  const read = Object.entries(found).map(([selector, values]) => [
    selector,
    values && [hex(values[0]!), hex(values[1]!), values[2], values[3]],
  ]);
  expect(Object.fromEntries(read)).toEqual(expected);
}

async function type(tab: number, text: string, label: string): Promise<void> {
  const area = `.pane[aria-label="${NAMES[tab - 1]}"]`;
  await screen(`${area} .xterm-rows`, (shown) => shown.includes("開始"));
  await app.browser.execute(
    (tab_id, data) => (window as any).__TAURI_INTERNALS__.invoke("write_input", { tab_id, data }),
    tab,
    `${text}\r`,
  );
  await screen(`${area} .st`, (shown) => shown === label);
}

test("computed_styles_match", async () => {
  // 状態の種類ごとの表示
  await type(2, "ask", "入力待ち");
  await type(3, "work", "実行中");
  await type(4, "/exit", "エラー・終了");
  await matches({
    ".top": ["#e6eaee", "#232a32", "14px", "44px"],
    '.ptab[aria-selected="true"]': ["#e6eaee", "#181d23", "14px", "36px"],
    ".sub": ["#e6eaee", "#181d23", "14px", "48px"],
    '.stab[aria-selected="true"]': ["#e6eaee", "#232a32", "14px", "32px"],
    ".pane.on .pane-h": ["#e6eaee", "#232a32", "12px", "32px"],
    ".stab .mark.done": ["#5fcb7f", "#15301e", "12px", "20px"],
    ".stab .mark.running": ["#6cb6ff", "#15293d", "12px", "20px"],
    ".stab .mark.waiting": ["#101418", "#f5a742", "12px", "20px"],
    ".stab .mark.error": ["#101418", "#ff7b7b", "12px", "20px"],
    ".sub .btn": ["#e6eaee", "―", "14px", "32px"],
    ".reopen": ["#a9b4bf", "―", "14px", "48px"],
    ".foot": ["#a9b4bf", "#181d23", "12px", "32px"],
  });

  // 終了の確認
  await click('[aria-label="テスト追加の終了"]');
  await screen(".dlg h2", (text) => text === "セッション「テスト追加」の終了");
  await matches({
    ".dlg h2": ["#e6eaee", "―", "16px", "24px"],
    ".dlg .btn.plain": ["#a9b4bf", "―", "14px", "32px"],
    ".dlg .btn.stop": ["#ff7b7b", "―", "14px", "32px"],
  });
  await click(".dlg .btn.plain");

  // 古い版で開き直したセッションと、帯
  writeFileSync(join(home.claude, "version.txt"), "2.1.200 (Claude Code)");
  await click('.pane[aria-label="返却処理"] .reopen .btn');
  await screen(".band:not([hidden])", (text) => text.includes("1件のセッションで、"));
  await matches({
    ".band": ["#e6eaee", "#232a32", "14px", "40px"],
    ".stab .mark.none": ["#101418", "#7a8794", "12px", "20px"],
  });

  // フォルダ表示
  await click(".sub .right .btn:last-child");
  await screen('[data-path="README.md"]', () => true);
  await click('[data-path="README.md"]');
  await matches({
    ".folder h2": ["#e6eaee", "―", "16px", "24px"],
    '.row[aria-selected="true"]': ["#e6eaee", "#3a444f", "14px", "32px"],
    ".acts .btn": ["#e6eaee", "―", "14px", "32px"],
  });

  // セッション開始画面
  await click(".sub > .btn");
  await screen(".start:not([hidden]) .clist", (text) => text === "閉じたセッションなし");
  await matches({
    ".form h1": ["#e6eaee", "―", "20px", "28px"],
    ".pick output": ["#a9b4bf", "#101418", "14px", "40px"],
    ".go .btn.primary": ["#7a8794", "#232a32", "14px", "40px"],
  });
  await click(".go .btn.plain");
});

test("terminal_fits_pane", async () => {
  // 表示中のターミナルは、行と列の数が表示領域の大きさに合い、はみ出さない
  const overflow = await app.browser.execute(() =>
    [...document.querySelectorAll<HTMLElement>(".pane:not([hidden]) .screen")].map((host) => {
      const area = host.getBoundingClientRect();
      const rows = host.querySelector(".xterm-screen")!.getBoundingClientRect();
      return [rows.bottom <= area.bottom + 1, rows.right <= area.right + 1, area.height - rows.height < 40];
    }),
  );
  expect(overflow).toEqual(Array(4).fill([true, true, true]));
});
