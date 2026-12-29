// 状態ごとのセッションの件数。
import { el, mark } from "./frame";
import type { State } from "./ipc";
import { STATE } from "./text";
import type { Workspace } from "./workspace";

export function renderFooter(host: HTMLElement, workspace: Workspace): void {
  const counts = workspace.counts();
  const states = Object.keys(STATE) as State[];
  const items = states.map((state) =>
    el("span", { class: "k" }, mark(state), `${STATE[state].label} ${counts[state]}件`),
  );
  const total = states.reduce((sum, state) => sum + counts[state], 0);
  host.replaceChildren(...items, el("span", { class: "path" }, `全 ${total} セッション`));
}
