// 画面と Rust の間の命令と知らせ（contract/commands.json と同じ内容）。
import { Channel, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type State = "running" | "waiting" | "done" | "error" | "none";
/** 受け取りなしの理由。old は古い版、late は知らせが届かないとき。 */
export type Reason = "old" | "late";

export interface Session {
  tab_id: number;
  name: string;
}
/** 分割の配置。panes と active は、セッションの番号。 */
export interface Layout {
  panes: number[];
  active: number;
  col_ratio: number;
  row_ratio: number;
}
/** 画面から保存する分。フォルダのパスは、Rust 側の値を使う。 */
export interface SavedProject {
  name: string;
  active: boolean;
  sessions: Session[];
  layout: Layout;
}
export interface Project extends SavedProject {
  path: string;
}
export interface ClosedSession {
  conversation_id: string;
  name: string;
  project_name: string;
  project_path: string;
  closed_at: string;
}
/** 履歴の1件。`last_prompt` は、名前がないときだけある。 */
export interface HistoryItem {
  conversation_id: string;
  name: string | null;
  last_prompt: string | null;
  last_used: string;
}
export interface Entry {
  name: string;
  is_folder: boolean;
  hidden: boolean;
}

export interface Workspace {
  projects: Project[];
  result: "ok" | "none" | "broken";
  broken_file: string | null;
}
export interface StartSession {
  project_path: string;
  cols: number;
  rows: number;
}
export interface Started {
  tab_id: number;
  name: string;
  state: "done" | "none";
  reason: "old" | null;
}
interface OpenSize {
  allow_fork: boolean;
  cols: number;
  rows: number;
}
/** 復元と開き直しはセッションの番号、一覧と履歴からの再開は会話の番号で指定する。 */
export type OpenSavedSession = OpenSize &
  ({ source: "restore" | "ended"; target_id: number } | { source: "closed" | "history"; target_id: string });
/** 開始したときは、mode、tab_id、name、state が必ずある。 */
export type Opened =
  | {
      result: "started";
      mode: "resumed" | "forked" | "new";
      notice: "record_missing" | null;
      tab_id: number;
      name: string;
      state: "done" | "none";
      reason: "old" | null;
    }
  | {
      result: "open_elsewhere";
      mode: null;
      notice: null;
      tab_id: null;
      name: null;
      state: null;
      reason: null;
    };
export interface ListFolder {
  project_path: string;
  relative_path: string;
  show_hidden: boolean;
}

export const ERRORS = [
  "folder_not_found",
  "folder_denied",
  "cli_not_found",
  "spawn_failed",
  "record_missing",
  "session_ended",
  "save_failed",
  "outside_project",
  "open_failed",
  "file_not_found",
  "file_blocked",
] as const;
export type ErrorKind = (typeof ERRORS)[number];

/** 命令が返したエラーの種類。それ以外の失敗は null。 */
export function errorKind(error: unknown): ErrorKind | null {
  return ERRORS.find((kind) => kind === error) ?? null;
}

type Output = (bytes: Uint8Array) => void;

function channel(output: Output): Channel<ArrayBuffer> {
  return new Channel((data) => output(new Uint8Array(data)));
}

export const loadWorkspace = () => invoke<Workspace>("load_workspace");
export const pickFolder = () => invoke<{ path: string | null }>("pick_folder");
export const checkFolder = (path: string) => invoke<void>("check_folder", { path });
export const startSession = (request: StartSession, output: Output) =>
  invoke<Started>("start_session", { ...request, output: channel(output) });
export const openSavedSession = (request: OpenSavedSession, output: Output) =>
  invoke<Opened>("open_saved_session", { ...request, output: channel(output) });
export const ackOutput = (tab_id: number) => invoke<void>("ack_output", { tab_id });
export const writeInput = (tab_id: number, data: string) => invoke<void>("write_input", { tab_id, data });
export const resizeSession = (tab_id: number, cols: number, rows: number) =>
  invoke<void>("resize_session", { tab_id, cols, rows });
export const closeSession = (tab_id: number) => invoke<{ listed: boolean }>("close_session", { tab_id });
export const saveLayout = (projects: SavedProject[]) => invoke<void>("save_layout", { projects });
export const listClosedSessions = () => invoke<{ items: ClosedSession[] }>("list_closed_sessions");
export const listHistory = (project_path: string) =>
  invoke<{ items: HistoryItem[] }>("list_history", { project_path });
export const listFolder = (request: ListFolder) => invoke<{ entries: Entry[] }>("list_folder", { ...request });
export const watchFolders = (project_path: string, folders: string[]) =>
  invoke<void>("watch_folders", { project_path, folders });
export const openInExplorer = (project_path: string, relative_path: string) =>
  invoke<void>("open_in_explorer", { project_path, relative_path });
export const openWithDefaultApp = (project_path: string, relative_path: string) =>
  invoke<void>("open_with_default_app", { project_path, relative_path });
export const exitApp = () => invoke<void>("exit_app");

/** セッションの出力以外の知らせ。 */
export interface Events {
  session_state: { tab_id: number; state: State; alive: boolean; reason: Reason | null };
  folder_changed: { folders: string[] };
  focus_session: { tab_id: number };
  save_failed: { message: string };
}

export function on<Name extends keyof Events>(
  name: Name,
  handler: (payload: Events[Name]) => void,
): Promise<UnlistenFn> {
  return listen<Events[Name]>(name, (event) => handler(event.payload));
}
