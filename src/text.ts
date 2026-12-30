// 画面の文言と、日時・パスの書式。
import type { Reason, State } from "./ipc";

export const STATE: Record<State, { mark: string; label: string }> = {
  running: { mark: "▶", label: "実行中" },
  waiting: { mark: "！", label: "入力待ち" },
  done: { mark: "✓", label: "完了" },
  error: { mark: "×", label: "エラー・終了" },
  none: { mark: "？", label: "受け取りなし" },
};

/** 確認と案内のダイアログ。cancel がないものは、閉じるだけの案内。 */
export interface DialogText {
  title: string;
  body: string[];
  cancel?: string;
  ok: string;
}

const CANCEL = "取り消し";
const CLOSE = "閉じる";

/** セッションの終了の確認。確認が不要な状態のときは null。 */
export function closeSessionText(name: string, state: State): DialogText | null {
  if (state === "done" || state === "error") return null;
  const body =
    state === "none"
      ? "状態の受け取りなしのため、作業中かどうかを確認できません。作業中のときは、作業が止まります。"
      : `${STATE[state].label}の作業は止まります。`;
  return { title: `セッション「${name}」の終了`, body: [body], cancel: CANCEL, ok: "終了" };
}

/** アプリの終了の確認。該当のない文は省き、どちらも0件のときは null。 */
export function exitText(counts: Record<State, number>): DialogText | null {
  const working = counts.running + counts.waiting;
  if (working + counts.none === 0) return null;
  const body: string[] = [];
  if (working > 0) body.push(`実行中か入力待ちのセッションが ${working}件あり、作業は止まります。`);
  if (counts.none > 0) body.push(`受け取りなしのセッションが ${counts.none}件あり、作業中のときは止まります。`);
  body.push("次に開いたとき、配置と会話の続きを表示します。");
  return { title: "ccterminal の終了", body, cancel: CANCEL, ok: "終了" };
}

/** `name` が null のときは、名前のない会話。 */
export function forkText(name: string | null): DialogText {
  return {
    title: "ほかのターミナルで開いている会話",
    body: [
      `${name === null ? "この会話" : `「${name}」`}は、ほかのターミナルで開いています。ここでは、分かれた会話として開始します。元の会話とは混ざりません。`,
      `新しい名前：${name === null ? "「セッション 2」などの連番" : `${name}（分岐）`}`,
    ],
    cancel: CANCEL,
    ok: "分かれた会話で開始",
  };
}

export function brokenText(file: string | null): DialogText {
  const body = ["前回の配置を読み取れないため、空の状態で起動しました。"];
  if (file) body.push(`元のファイルは、別の名前で残しています：${file}`);
  return { title: "保存した配置の読み取り失敗", body, ok: CLOSE };
}

export const SAVE_FAILED: DialogText = {
  title: "配置の保存失敗",
  body: ["配置を保存できません。空き容量を確認してください。次の変更のときに、もう一度保存します。"],
  ok: CLOSE,
};

/** 受け取りなしの帯。 */
export function bandText(count: number): string {
  return `${count}件のセッションで、状態の色と通知を使えません。Claude Code の操作は、そのまま可能です。`;
}

/** 帯の詳細。該当のない理由は省く。 */
export function bandDetail(counts: Record<Reason, number>): {
  title: string;
  items: { heading: string; body: string }[];
  ok: string;
} {
  const items = [];
  if (counts.old > 0) {
    items.push({
      heading: `古い版の Claude Code：${counts.old}件`,
      body: "ターミナルで claude update を実行して更新し、セッションを開き直すと、状態の色と通知を使えます。",
    });
  }
  if (counts.late > 0) {
    items.push({
      heading: `知らせが届かないセッション：${counts.late}件`,
      body: "開始から10秒たっても、状態の知らせが届いていません。届いた時点で、自動で色の表示に変わります。",
    });
  }
  return { title: `状態の受け取りなし（${counts.old + counts.late}件）`, items, ok: CLOSE };
}

/** セッションの表示領域に出す案内。 */
export const PANE = {
  recordMissing: "前の会話の記録が消えているため、新しい会話として開始しました。",
  folderMissing: (path: string) => `フォルダが見つかりません：${path}`,
  cliMissing: "Claude Code が見つかりません。導入してから、開き直してください。",
  reopen: "会話の続きから再開",
};

/** セッション開始画面の案内。 */
export const START = {
  folder_required: "フォルダを選択すると、開始できます。",
  ready: "開始できます。",
  folder_not_found: "フォルダが見つかりません。別のフォルダを選択してください。",
  folder_denied: "フォルダを閲覧できません。別のフォルダを選択してください。",
  cli_not_found: "Claude Code が見つかりません。導入してから、もう一度開始してください。",
  spawn_failed: "Claude Code を起動できません。ターミナルで claude を実行し、動作を確認してください。",
  recordMissing: (name: string) =>
    `「${name}」は会話の記録が消えているため再開できず、一覧から消去しました。同じフォルダで、新しく開始できます。`,
  historyMissing: "この会話は、記録が消えているため再開できません。同じフォルダで、新しく開始できます。",
  closedFolderMissing: (path: string) => `フォルダが見つからないため、再開できません：${path}`,
  empty: "閉じたセッションなし",
  historyEmpty: "履歴はありません",
  historyReading: "履歴の読み取り中",
};

/** フォルダ表示の案内。 */
export const FOLDER = {
  denied: "このフォルダを閲覧できません。",
  blocked:
    "実行できる種類のファイルのため、ここでは開きません。必要なときは、エクスプローラーから開いてください。",
  waiting: "入力待ちの間は、パス入力を使えません。",
  ended: "Claude Code の終了後は、パス入力を使えません。",
};

/** 相対の時間と日時。例: 2時間前（12/29 9:30） */
export function closedAt(value: string, now = new Date()): string {
  const at = new Date(value);
  if (Number.isNaN(at.getTime())) return "―";
  // 時計のずれで先の時刻になったときは、0分前にする
  const minutes = Math.max(0, Math.floor((now.getTime() - at.getTime()) / 60_000));
  const hours = Math.floor(minutes / 60);
  const relative = minutes < 60 ? `${minutes}分前` : hours < 24 ? `${hours}時間前` : `${Math.floor(hours / 24)}日前`;
  const minute = String(at.getMinutes()).padStart(2, "0");
  return `${relative}（${at.getMonth() + 1}/${at.getDate()} ${at.getHours()}:${minute}）`;
}

/** セッションに入力するパス。空白を含むときだけ引用符で囲み、続けて入力できるように空白を1文字付ける。 */
export function pathInput(relativePath: string): string {
  const path = relativePath.replaceAll("\\", "/");
  return `${/\s/.test(path) ? `"${path}"` : path} `;
}
