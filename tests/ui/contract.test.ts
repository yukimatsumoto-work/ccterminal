import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { Channel } from "@tauri-apps/api/core";
import { afterEach, expect, test } from "vitest";
import contract from "../../contract/commands.json";
import * as ipc from "../../src/ipc";

type Fields = Record<string, string>;
const types: Record<string, Fields> = contract.types;
const commands: Record<string, { request: Fields; response: Fields }> = contract.commands;
const events: Record<string, Fields> = contract.events;

afterEach(clearMocks);

/** 値が、定義の型の書き方に合うかどうか。 */
function fits(kind: string, value: unknown): boolean {
  if (kind.endsWith("?")) return value === null || fits(kind.slice(0, -1), value);
  if (kind.endsWith("[]")) return Array.isArray(value) && value.every((item) => fits(kind.slice(0, -2), item));
  if (kind === "integer/string") return fits("integer", value) || fits("string", value);
  if (kind === "integer") return Number.isInteger(value);
  if (kind === "channel") return value instanceof Channel;
  if (["string", "number", "boolean"].includes(kind)) return typeof value === kind;
  const fields = types[kind];
  if (fields) return problems(fields, value).length === 0;
  return typeof value === "string" && kind.split("|").includes(value);
}

/** 過不足のある項目と、型の違う項目。 */
function problems(fields: Fields, value: unknown): string[] {
  const item = (value ?? {}) as Record<string, unknown>;
  const names = new Set([...Object.keys(fields), ...Object.keys(item)]);
  return [...names].filter((name) => !(name in item) || !(name in fields) || !fits(fields[name] ?? "", item[name]));
}

// 次の値は、型の検査（tsc）で src/ipc.ts の型と、試験で定義と照合する
const layout: ipc.Layout = { panes: [1], active: 1, col_ratio: 0.5, row_ratio: 0.5 };
const saved: ipc.SavedProject = { name: "名前", active: true, sessions: [{ tab_id: 1, name: "名前" }], layout };
const size = { cols: 80, rows: 24 };
const started: ipc.Started = { tab_id: 1, name: "名前", state: "none", reason: "old" };
const none = { mode: null, notice: null, tab_id: null, name: null, state: null, reason: null };

/** 命令ごとの、呼び出しと戻り値の例。 */
const calls: Record<string, { call: () => Promise<unknown>; responses: unknown[] }> = {
  load_workspace: {
    call: ipc.loadWorkspace,
    responses: [
      { projects: [{ ...saved, path: "C:\\work" }], result: "ok", broken_file: null },
      { projects: [], result: "broken", broken_file: "名前" },
    ] satisfies ipc.Workspace[],
  },
  pick_folder: { call: ipc.pickFolder, responses: [{ path: "C:\\work" }, { path: null }] },
  check_folder: { call: () => ipc.checkFolder("C:\\work"), responses: [] },
  start_session: {
    call: () => ipc.startSession({ project_path: "C:\\work", ...size }, () => {}),
    responses: [started, { ...started, state: "done", reason: null }] satisfies ipc.Started[],
  },
  open_saved_session: {
    call: () => ipc.openSavedSession({ source: "restore", target_id: 1, allow_fork: true, ...size }, () => {}),
    responses: [
      { ...started, result: "started", mode: "new", notice: "record_missing" },
      { ...none, result: "open_elsewhere" },
    ] satisfies ipc.Opened[],
  },
  ack_output: { call: () => ipc.ackOutput(1), responses: [] },
  write_input: { call: () => ipc.writeInput(1, "文字"), responses: [] },
  resize_session: { call: () => ipc.resizeSession(1, 80, 24), responses: [] },
  close_session: { call: () => ipc.closeSession(1), responses: [{ listed: true }] },
  save_layout: { call: () => ipc.saveLayout([saved]), responses: [] },
  list_closed_sessions: {
    call: ipc.listClosedSessions,
    responses: [
      {
        items: [
          {
            conversation_id: "番号",
            name: "名前",
            project_name: "名前",
            project_path: "C:\\work",
            closed_at: "2026-12-29T09:30:00+09:00",
          },
        ],
      },
    ] satisfies { items: ipc.ClosedSession[] }[],
  },
  list_history: {
    call: () => ipc.listHistory("C:\\work"),
    responses: [
      {
        items: [
          { conversation_id: "番号", name: "名前", last_prompt: null, last_used: "2026-12-29T00:30:00Z" },
          { conversation_id: "番号", name: null, last_prompt: "指示", last_used: "2026-12-29T00:30:00Z" },
        ],
      },
    ] satisfies { items: ipc.HistoryItem[] }[],
  },
  list_folder: {
    call: () => ipc.listFolder({ project_path: "C:\\work", relative_path: "", show_hidden: false }),
    responses: [{ entries: [{ name: "名前", is_folder: true, hidden: false }] }] satisfies { entries: ipc.Entry[] }[],
  },
  watch_folders: { call: () => ipc.watchFolders("C:\\work", [""]), responses: [] },
  open_in_explorer: { call: () => ipc.openInExplorer("C:\\work", "src"), responses: [] },
  open_with_default_app: { call: () => ipc.openWithDefaultApp("C:\\work", "a.txt"), responses: [] },
  exit_app: { call: ipc.exitApp, responses: [] },
};

test("calls_match_contract", async () => {
  expect(Object.keys(calls).sort()).toEqual(Object.keys(commands).sort());
  for (const [name, { call, responses }] of Object.entries(calls)) {
    const sent: { command: string; args: unknown }[] = [];
    mockIPC((command, args) => {
      sent.push({ command, args });
      return responses[0] ?? null;
    });
    const result = await call();
    expect(result).toEqual(responses[0] ?? null);
    expect(sent.map(({ command }) => command)).toEqual([name]);
    expect(problems(commands[name]!.request, sent[0]!.args), name).toEqual([]);
    for (const response of responses) expect(problems(commands[name]!.response, response), name).toEqual([]);
    if (responses.length === 0) expect(commands[name]!.response, name).toEqual({});
  }
  const closed = { source: "closed", target_id: "番号", allow_fork: false, ...size } satisfies ipc.OpenSavedSession;
  expect(problems(commands.open_saved_session!.request, { ...closed, output: new Channel() })).toEqual([]);
});

test("output_arrives_as_bytes", async () => {
  const received: Uint8Array[] = [];
  mockIPC((_, args) => {
    const { output } = args as { output: Channel<ArrayBuffer> };
    output.onmessage(new Uint8Array([0xe6, 0x96, 0x87]).buffer);
    return started;
  });
  await ipc.startSession({ project_path: "C:\\work", ...size }, (bytes) => received.push(bytes));
  expect(received).toEqual([new Uint8Array([0xe6, 0x96, 0x87])]);
});

test("events_match_contract", async () => {
  const samples: { [Name in keyof ipc.Events]: ipc.Events[Name] } = {
    session_state: { tab_id: 1, state: "none", alive: true, reason: "late" },
    folder_changed: { folders: ["", "src"] },
    focus_session: { tab_id: 1 },
    save_failed: { message: "storage_full" },
  };
  // 出力は、命令に渡した送り先へ届く
  expect(["output", ...Object.keys(samples)].sort()).toEqual(Object.keys(events).sort());
  mockIPC(() => {}, { shouldMockEvents: true });
  for (const [name, sample] of Object.entries(samples)) {
    expect(problems(events[name]!, sample), name).toEqual([]);
    const received: unknown[] = [];
    await ipc.on(name as keyof ipc.Events, (payload) => received.push(payload));
    await emit(name, sample);
    expect(received, name).toEqual([sample]);
  }
});

test("errors_match_contract", async () => {
  expect([...ipc.ERRORS].sort()).toEqual([...contract.errors].sort());
  mockIPC(() => Promise.reject("folder_denied"));
  const error = await ipc.checkFolder("C:\\work").catch((error: unknown) => error);
  expect(ipc.errorKind(error)).toBe("folder_denied");
  expect(ipc.errorKind(new Error("通信の失敗"))).toBeNull();
});
