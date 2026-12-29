import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import { APP, createHome, type Home, launch, type Running } from "./driver";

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

/** 試験で起動したアプリのウィンドウを操作し、起動中の数と、最小化されているかどうかを返す。 */
function windows(action: "minimize" | "read"): { count: number; minimized: boolean } {
  const script = `
    Add-Type -Namespace W -Name U -MemberDefinition @'
      [DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr h, int c);
      [DllImport("user32.dll")] public static extern bool IsIconic(System.IntPtr h);
'@
    $all = @(Get-Process ccterminal | Where-Object { $_.Path -eq '${APP}' })
    $handle = $all[0].MainWindowHandle
    if ('${action}' -eq 'minimize') { [void][W.U]::ShowWindow($handle, 6) }
    "$($all.Count) $([W.U]::IsIconic($handle))"`;
  const output = execFileSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8" });
  const [count, minimized] = output.trim().split(" ");
  return { count: Number(count), minimized: minimized === "True" };
}

/** 画面から命令を呼ぶ。`error` という項目名は、操作の道具が通信の失敗とみなすため使わない。 */
function invoke(command: string, args: object = {}): Promise<unknown> {
  return app.browser.execute(
    (name, value) =>
      (window as any).__TAURI_INTERNALS__.invoke(name, value).then(
        (result: unknown) => ({ result }),
        (refused: unknown) => ({ refused }),
      ),
    command,
    args,
  );
}

test("second_instance_exits", async () => {
  expect(windows("minimize")).toEqual({ count: 1, minimized: true });
  const second = spawn(APP, { env: home.env, stdio: "ignore" });
  const code = await new Promise((done) => {
    const limit = setTimeout(() => {
      second.kill();
      done("終了しない");
    }, 15_000);
    second.once("exit", (value) => {
      clearTimeout(limit);
      done(value);
    });
  });
  expect(code).toBe(0);
  // 1つ目は動き続け、最小化から元に戻る
  expect(windows("read")).toEqual({ count: 1, minimized: false });
  expect(await app.browser.getTitle()).toBe("ccterminal");
});

test("commands_reach_rust", async () => {
  expect(await invoke("load_workspace")).toEqual({
    result: { projects: [], result: "none", broken_file: null },
  });
  const project = join(home.root, "備品貸出");
  mkdirSync(join(project, "資料"), { recursive: true });
  writeFileSync(join(project, ".env"), "");
  expect(await invoke("check_folder", { path: project })).toEqual({ result: null });
  expect(await invoke("check_folder", { path: join(project, "ない") })).toEqual({ refused: "folder_not_found" });
  const list = { project_path: project, relative_path: "", show_hidden: true };
  expect(await invoke("list_folder", list)).toEqual({
    result: {
      entries: [
        { name: "資料", is_folder: true, hidden: false },
        { name: ".env", is_folder: false, hidden: true },
      ],
    },
  });
  expect(await invoke("list_folder", { ...list, relative_path: ".." })).toEqual({ refused: "outside_project" });
  expect(await invoke("write_input", { tab_id: 1, data: "a" })).toEqual({ refused: "session_ended" });
  // 項目の名前が違う引数は、受け付けない
  expect(await invoke("check_folder", { folder: project })).toHaveProperty("refused");
});
