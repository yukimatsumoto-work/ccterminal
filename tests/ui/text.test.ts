import { expect, test } from "vitest";
import * as text from "../../src/text";

const none = { running: 0, waiting: 0, done: 0, error: 0, none: 0 };

test("relative_time_boundaries", () => {
  // 端末の時差に関係なく確かめるため、現地の日時で作る
  const now = new Date(2026, 11, 29, 11, 30, 0);
  const before = (seconds: number) => text.closedAt(new Date(now.getTime() - seconds * 1000).toISOString(), now);
  const [minute, hour, day] = [60, 3600, 86400];
  expect(before(2 * hour)).toBe("2時間前（12/29 9:30）");
  for (const [seconds, expected] of [
    [-30, "0分前"],
    [0, "0分前"],
    [minute - 1, "0分前"],
    [minute, "1分前"],
    [hour - 1, "59分前"],
    [hour, "1時間前"],
    [day - 1, "23時間前"],
    [day, "1日前"],
    [30 * day, "30日前"],
  ] as const) {
    expect(before(seconds).split("（")[0], `${seconds}秒`).toBe(expected);
  }
  // 年の境目と、分の2桁
  expect(text.closedAt(new Date(2026, 11, 31, 23, 5).toISOString(), new Date(2027, 0, 1, 0, 5))).toBe(
    "1時間前（12/31 23:05）",
  );
  expect(text.closedAt("読めない日時", now)).toBe("―");
});

test("path_with_space", () => {
  expect(text.pathInput("src/画面/貸出一覧.tsx")).toBe("src/画面/貸出一覧.tsx ");
  expect(text.pathInput("資料/備品 一覧.xlsx")).toBe('"資料/備品 一覧.xlsx" ');
  expect(text.pathInput("src\\a b\\c.ts")).toBe('"src/a b/c.ts" ');
});

test("exit_text_omits_empty", () => {
  const last = "次に開いたとき、配置と会話の続きを表示します。";
  const working = "実行中か入力待ちのセッションが 3件あり、作業は止まります。";
  const unknown = "受け取りなしのセッションが 2件あり、作業中のときは止まります。";
  expect(text.exitText({ ...none, running: 2, waiting: 1, none: 2 })?.body).toEqual([working, unknown, last]);
  expect(text.exitText({ ...none, running: 2, waiting: 1 })?.body).toEqual([working, last]);
  expect(text.exitText({ ...none, none: 2 })?.body).toEqual([unknown, last]);
  expect(text.exitText({ ...none, done: 4, error: 1 })).toBeNull();
});

test("close_text_by_state", () => {
  expect(text.closeSessionText("画面修正", "running")).toEqual({
    title: "セッション「画面修正」の終了",
    body: ["実行中の作業は止まります。"],
    cancel: "取り消し",
    ok: "終了",
  });
  expect(text.closeSessionText("画面修正", "waiting")?.body).toEqual(["入力待ちの作業は止まります。"]);
  expect(text.closeSessionText("画面修正", "none")?.body[0]).toMatch(/^状態の受け取りなしのため/);
  expect(text.closeSessionText("画面修正", "done")).toBeNull();
  expect(text.closeSessionText("画面修正", "error")).toBeNull();
});

test("band_detail_omits_empty", () => {
  const headings = (old: number, late: number) => text.bandDetail({ old, late }).items.map(({ heading }) => heading);
  expect(headings(3, 1)).toEqual(["古い版の Claude Code：3件", "知らせが届かないセッション：1件"]);
  expect(headings(0, 1)).toEqual(["知らせが届かないセッション：1件"]);
  expect(headings(3, 0)).toEqual(["古い版の Claude Code：3件"]);
  expect(text.bandDetail({ old: 3, late: 1 }).title).toBe("状態の受け取りなし（4件）");
});
