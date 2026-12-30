// 実物のアプリを起動し、画面を操作する。設定ファイルと会話の記録は、試験ごとの一時フォルダに置く。
import { type ChildProcess, spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { createServer, connect } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { type Browser, remote } from "webdriverio";

const ROOT = resolve(import.meta.dirname, "../..");
const TOOLS = join(ROOT, ".tools");
const TARGET = join(ROOT, "src-tauri/target/debug");
export const APP = join(TARGET, "ccterminal.exe");

/** 試験用の利用者のフォルダ。 */
export interface Home {
  root: string;
  /** 設定ファイルのフォルダ。 */
  settings: string;
  /** 代役の動きを変えるファイルと、会話の記録のフォルダ。 */
  claude: string;
  env: NodeJS.ProcessEnv;
  remove(): void;
}

/** 一時フォルダを作り、代役を `claude.exe` として置く。代役がないときは CLI なしの状態になる。 */
export function createHome(): Home {
  const root = mkdtempSync(join(tmpdir(), "ccterminal-e2e-"));
  const claude = join(root, ".claude");
  const bin = join(root, ".local", "bin");
  const roaming = join(root, "AppData", "Roaming");
  // 画面の部品（WebView2）は、このフォルダがないと起動しない
  const local = join(root, "AppData", "Local");
  for (const folder of [claude, bin, roaming, local]) mkdirSync(folder, { recursive: true });
  const fake = join(TARGET, "examples", "fake_claude.exe");
  if (existsSync(fake)) copyFileSync(fake, join(bin, "claude.exe"));

  const env: NodeJS.ProcessEnv = {};
  for (const [name, value] of Object.entries(process.env)) {
    if (!/^(CLAUDE|ANTHROPIC|PATH$|APPDATA$|LOCALAPPDATA$|USERPROFILE$)/i.test(name)) env[name] = value;
  }
  Object.assign(env, {
    // 利用者の CLI を見つけないように、Windows の標準の場所だけにする
    PATH: [join(process.env.SystemRoot ?? "C:\\Windows", "System32"), process.env.SystemRoot].join(";"),
    APPDATA: roaming,
    LOCALAPPDATA: local,
    USERPROFILE: root,
    FAKE_CLAUDE_DIR: claude,
  });
  return {
    root,
    settings: join(roaming, "ccterminal"),
    claude,
    env,
    remove: () => rmSync(root, { recursive: true, force: true, maxRetries: 20, retryDelay: 200 }),
  };
}

function freePort(): Promise<number> {
  return new Promise((done, fail) => {
    const server = createServer();
    server.once("error", fail);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      server.close(() => done(typeof address === "object" && address ? address.port : 0));
    });
  });
}

async function waitForPort(port: number): Promise<void> {
  for (let i = 0; i < 100; i++) {
    const open = await new Promise<boolean>((done) => {
      const socket = connect(port, "127.0.0.1");
      socket.once("connect", () => done(true));
      socket.once("error", () => done(false));
      socket.once("close", () => socket.destroy());
      socket.once("connect", () => socket.end());
    });
    if (open) return;
    await new Promise((next) => setTimeout(next, 100));
  }
  throw new Error("tauri-driver が起動しない");
}

export interface Running {
  browser: Browser;
  /** アプリと操作の道具を終える。 */
  stop(): Promise<void>;
}

/** アプリを起動し、画面を操作できる状態にする。`application` を省略したときは、開発用のアプリ。 */
export async function launch(home: Home, application = APP): Promise<Running> {
  const [port, nativePort] = [await freePort(), await freePort()];
  const driver: ChildProcess = spawn(
    join(TOOLS, "bin", "tauri-driver.exe"),
    [
      ...["--port", String(port)],
      ...["--native-port", String(nativePort)],
      ...["--native-driver", join(TOOLS, "msedgedriver.exe")],
    ],
    { env: home.env, stdio: "ignore", windowsHide: true },
  );
  const ended = new Promise<void>((done) => driver.once("exit", () => done()));
  const kill = async () => {
    driver.kill();
    await ended;
  };
  try {
    await waitForPort(port);
    const browser = await remote({
      hostname: "127.0.0.1",
      port,
      logLevel: "error",
      connectionRetryCount: 0,
      connectionRetryTimeout: 40_000,
      capabilities: {
        browserName: "wry",
        "wdio:enforceWebDriverClassic": true,
        "tauri:options": { application },
      } as WebdriverIO.Capabilities,
    });
    const stop = async () => {
      // アプリが自分で終わった後は、終了の指示が失敗する
      await browser.deleteSession().catch(() => {});
      await kill();
    };
    // 接続した直後は、画面の部品がまだないことがある
    const ready = () => browser.execute(() => document.querySelector(".sub > .btn") !== null);
    try {
      await browser.waitUntil(ready, { timeout: 15_000, interval: 50, timeoutMsg: "画面の部品が表示されない" });
    } catch (error) {
      await stop();
      throw error;
    }
    return { browser, stop };
  } catch (error) {
    await kill();
    throw error;
  }
}
