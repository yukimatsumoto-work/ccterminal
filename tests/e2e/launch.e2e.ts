import { afterAll, beforeAll, expect, test } from "vitest";
import { createHome, type Home, launch, type Running } from "./driver";

let home: Home;
let app: Running;

beforeAll(async () => {
  home = createHome();
  app = await launch(home);
});

afterAll(async () => {
  await app?.stop();
  home.remove();
});

test("launches_and_reads_title", async () => {
  expect(await app.browser.getTitle()).toBe("ccterminal");
  expect(await app.browser.$("#app").isExisting()).toBe(true);
  // 開発用のサーバーではなく、アプリに含めた画面が表示されている
  expect(await app.browser.getUrl()).toMatch(/^http:\/\/tauri\.localhost\//);
});
