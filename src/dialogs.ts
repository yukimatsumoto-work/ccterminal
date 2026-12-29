// 確認と案内のダイアログ。
import { el } from "./frame";
import type { State } from "./ipc";
import { brokenText, closeSessionText, type DialogText, exitText, SAVE_FAILED } from "./text";

/** 表示中と、表示待ちのダイアログの題。 */
const waiting = new Set<string>();
let last: Promise<unknown> = Promise.resolve();

interface Content {
  title: string;
  body: Node[];
  cancel?: string | undefined;
  ok: string;
  /** 同意のボタンの色。stop は作業が止まる操作。 */
  kind?: "stop" | "primary";
}

/**
 * ダイアログを表示する。同意したときだけ true。
 * 重なるときは順に表示し、同じ題のものが残っている間は、新しく表示しない。
 */
export function showDialog(content: Content): Promise<boolean> {
  if (waiting.has(content.title)) return Promise.resolve(false);
  waiting.add(content.title);
  const shown = last.then(() => open(content));
  last = shown;
  return shown;
}

function open({ title, body, cancel, ok, kind }: Content): Promise<boolean> {
  return new Promise((done) => {
    const back = document.activeElement;
    const heading = el("h2", { id: "dialog-title" }, title);
    const go = el("div", { class: "go" });
    const box = { class: "dlg", role: "dialog", "aria-modal": "true", "aria-labelledby": heading.id };
    const layer = el("div", { class: "ov" }, el("div", box, heading, ...body, go));
    const close = (accepted: boolean) => {
      layer.remove();
      window.removeEventListener("keydown", onKey, true);
      waiting.delete(title);
      if (back instanceof HTMLElement && back.isConnected) back.focus();
      done(accepted);
    };
    const button = (label: string, style: string, accepted: boolean) => {
      const element = el("button", { class: `btn ${style}` }, label);
      element.addEventListener("click", () => close(accepted));
      go.append(element);
      return element;
    };
    const buttons = cancel ? [button(cancel, "plain", false)] : [];
    buttons.push(button(ok, kind ?? "", true));
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        close(false);
      }
      if (event.key === "Tab") {
        // 後ろの画面には移らない
        event.preventDefault();
        event.stopPropagation();
        const at = buttons.indexOf(document.activeElement as HTMLButtonElement) + (event.shiftKey ? -1 : 1);
        buttons[(at + buttons.length) % buttons.length]!.focus();
      }
    };
    window.addEventListener("keydown", onKey, true);
    document.body.append(layer);
    buttons[0]!.focus();
  });
}

/** 文だけのダイアログ。 */
export function ask({ title, body, cancel, ok }: DialogText, kind?: "stop" | "primary"): Promise<boolean> {
  const lines = body.flatMap((line, at) => (at === 0 ? [line] : [el("br"), line]));
  return showDialog({ title, body: [el("p", {}, ...lines)], cancel, ok, ...(kind && { kind }) });
}

/** セッションを終了してよいかどうか。作業の止まるおそれがないときは、確認しない。 */
export async function confirmClose(name: string, state: State): Promise<boolean> {
  const text = closeSessionText(name, state);
  return text === null || ask(text, "stop");
}

/** アプリを終了してよいかどうか。 */
export async function confirmExit(counts: Record<State, number>): Promise<boolean> {
  const text = exitText(counts);
  return text === null || ask(text, "stop");
}

export function showBroken(file: string | null): Promise<boolean> {
  return ask(brokenText(file));
}

export function showSaveFailed(): Promise<boolean> {
  return ask(SAVE_FAILED);
}
