// セッションの表示領域と、分割、境界の移動。
import { el, icon, mark } from "./frame";
import * as ipc from "./ipc";
import type { State } from "./ipc";
import { TerminalView } from "./terminal";
import { PANE, STATE } from "./text";
import type { Workspace } from "./workspace";

interface Size {
  cols: number;
  rows: number;
}

/** セッション1つ分の表示領域。分割を解除しても残し、出力を受け取り続ける。 */
export class Pane {
  readonly element = el("section", { class: "pane", hidden: true });
  readonly view: TerminalView;
  /** セッションの番号。開始の応答が届くまでは null。 */
  tab: number | null;

  private readonly name = el("span");
  private readonly label = el("span", { class: "st" });
  private readonly hide = el("button", { class: "x", title: "分割解除（セッションは継続）" }, icon("hide"));
  private readonly note = el("div", { class: "note", role: "status", hidden: true });
  private readonly reopen = el("button", { class: "btn" }, "開き直し");
  private readonly ended = el("div", { class: "reopen", hidden: true }, el("span", {}, PANE.reopen), this.reopen);
  private state: State | null = null;
  /** 起動の命令の完了。待つ間の入力は、完了してから送る。 */
  private ready: Promise<unknown> = Promise.resolve();
  private opening = false;
  private visible = true;
  private sight: IntersectionObserver | undefined;
  private unsentAck = false;

  constructor(tab: number | null, actions: { hide(tab: number): void; reopen(tab: number): void }) {
    this.tab = tab;
    const screen = el("div", { class: "screen" });
    const header = el("header", { class: "pane-h" }, this.name, this.label, this.hide);
    this.element.append(header, this.note, screen, this.ended);
    const call = (action: (tab: number) => void) => () => {
      if (this.tab !== null) action(this.tab);
    };
    this.hide.addEventListener("click", call(actions.hide));
    this.reopen.addEventListener("click", call(actions.reopen));
    this.view = new TerminalView(screen, {
      write: (data) => this.ready.then(() => ipc.writeInput(this.tab ?? 0, data)),
      ack: () => this.ack(),
      resize: () => this.resize(),
    });
    // xterm.js と同じ条件で使い、xterm.js が受け取った後に届くように、`view` より後に始める
    if ("IntersectionObserver" in window) {
      this.sight = new IntersectionObserver((entries) => {
        this.visible = entries.at(-1)!.isIntersecting;
        this.fit();
      });
      this.sight.observe(screen);
    }
  }

  get size(): Size {
    const { cols, rows } = this.view.terminal;
    return { cols, rows };
  }

  /**
   * 起動の命令を実行し、出力をこの領域に表示する。
   * Rust 側は起動が終わるまで番号を知らないため、その間の完了の知らせと大きさは、応答の後に送る。
   */
  async open<T extends { tab_id: number | null }>(
    run: (size: Size, output: (bytes: Uint8Array) => void) => Promise<T>,
  ): Promise<T> {
    const { size } = this;
    let first = true;
    this.opening = true;
    this.unsentAck = false;
    this.view.setAlive(true);
    const running = run(size, (bytes) => {
      // 前の Claude Code の表示と設定を残さない
      if (first) this.view.terminal.reset();
      first = false;
      this.view.output(bytes);
    });
    this.ready = running.catch(() => {});
    try {
      const result = await running;
      this.tab = result.tab_id ?? this.tab;
      return result;
    } finally {
      this.opening = false;
      if (this.unsentAck) this.ack();
      if (size.cols !== this.size.cols || size.rows !== this.size.rows) this.resize();
    }
  }

  /**
   * 行と列の数を合わせる。隠れていた領域は、見えたという知らせの後に合わせる。
   * xterm.js は隠れている間は描画を止めるため、再表示と同時に縮めると、表示位置が先頭に戻る。
   */
  fit(): void {
    if (this.visible) this.view.fit();
  }

  /** 表示領域の上に出す案内。null で消す。 */
  setNote(text: string | null, bad = false): void {
    this.note.hidden = text === null;
    this.note.classList.toggle("bad", bad);
    const close = el("button", { class: "x", "aria-label": "案内を閉じる", title: "案内を閉じる" }, icon("close"));
    close.addEventListener("click", () => {
      this.setNote(null);
      this.fit();
    });
    this.note.replaceChildren(el("span", {}, text ?? ""), close);
  }

  update(name: string, state: State, alive: boolean, active: boolean, split: boolean): void {
    if (this.name.textContent !== name) {
      this.name.textContent = name;
      this.element.setAttribute("aria-label", name);
      this.hide.setAttribute("aria-label", `${name}の分割解除`);
    }
    if (this.state !== state) {
      this.element.querySelector(".mark")?.remove();
      this.name.before(mark(state));
      this.label.textContent = STATE[state].label;
      this.state = state;
    }
    this.element.classList.toggle("on", active);
    this.hide.hidden = !split;
    this.ended.hidden = alive;
    this.view.setAlive(alive);
  }

  /** 開き直しの間は、二重に押せないようにする。 */
  setBusy(busy: boolean): void {
    this.reopen.disabled = busy;
  }

  dispose(): void {
    this.sight?.disconnect();
    this.view.dispose();
    this.element.remove();
  }

  private ack(): void {
    if (this.opening || this.tab === null) this.unsentAck = true;
    else {
      this.unsentAck = false;
      void ipc.ackOutput(this.tab);
    }
  }

  private resize(): void {
    if (!this.opening && this.tab !== null) void ipc.resizeSession(this.tab, this.size.cols, this.size.rows);
  }
}

export interface PaneActions {
  /** 操作の対象、分割、境界の位置が変わった。 */
  changed(): void;
  reopen(tab: number): void;
}

type Side = "col_ratio" | "row_ratio";

export class Panes {
  private readonly panes = new Map<number, Pane>();
  private readonly dividers: Record<Side, HTMLElement>;
  /** 境界の交わる点。幅と高さを同時に変える。 */
  private readonly cross = this.divider("c", ["col_ratio", "row_ratio"]);
  private dragging = false;

  constructor(
    private readonly host: HTMLElement,
    private readonly workspace: Workspace,
    private readonly actions: PaneActions,
  ) {
    this.dividers = { col_ratio: this.divider("v", ["col_ratio"]), row_ratio: this.divider("h", ["row_ratio"]) };
    host.append(this.cross, ...Object.values(this.dividers));
    let timer: ReturnType<typeof setTimeout> | undefined;
    // ウィンドウの大きさの変更の間は、最後の大きさだけを伝える
    new ResizeObserver(() => {
      clearTimeout(timer);
      timer = setTimeout(() => this.fit(), 100);
    }).observe(host);
  }

  get(tab: number): Pane | undefined {
    return this.panes.get(tab);
  }

  /** 表示領域を作る。番号が決まっていないときは、開始の後に `add` で加える。 */
  create(tab: number | null = null): Pane {
    const pane = new Pane(tab, {
      hide: (tab) => {
        this.workspace.unsplit(tab);
        this.actions.changed();
        this.focus();
      },
      reopen: (tab) => this.actions.reopen(tab),
    });
    // ほかの領域と同じ大きさで始め、表示した直後の描き直しを減らす
    const shown = [...this.panes.values()].find(({ element }) => !element.hidden);
    if (shown) pane.view.terminal.resize(shown.size.cols, shown.size.rows);
    const activate = (event: Event) => {
      if ((event.target as Element).closest("button") || pane.tab === null) return;
      if (this.workspace.session?.tab_id === pane.tab) return;
      this.workspace.selectSession(pane.tab);
      this.actions.changed();
    };
    pane.element.addEventListener("pointerdown", activate);
    pane.element.addEventListener("focusin", activate);
    pane.element.querySelector(".pane-h")!.addEventListener("click", (event) => {
      if (!(event.target as Element).closest("button")) pane.view.focus();
    });
    this.host.append(pane.element);
    if (tab !== null) this.panes.set(tab, pane);
    return pane;
  }

  add(pane: Pane): void {
    if (pane.tab !== null) this.panes.set(pane.tab, pane);
  }

  remove(tab: number): void {
    this.panes.get(tab)?.dispose();
    this.panes.delete(tab);
  }

  render(): void {
    const { project, session } = this.workspace;
    const shown = project?.layout.panes ?? [];
    for (const [tab, pane] of this.panes) {
      const at = shown.indexOf(tab);
      pane.element.hidden = at < 0;
      // 入力の途中で外れないように、部品は動かさず、並び順だけを変える
      pane.element.style.order = String(at);
      pane.element.style.gridColumn = shown.length === 3 && at === 2 ? "1 / 3" : "";
      const name = this.workspace.find(tab)?.session.name ?? "";
      const { state, alive } = this.workspace.status(tab);
      pane.update(name, state, alive, tab === session?.tab_id, shown.length > 1);
    }
    this.place();
    this.fit();
  }

  /** 操作中のセッションに、続けて入力できるようにする。 */
  focus(): void {
    const tab = this.workspace.session?.tab_id;
    if (tab !== undefined) this.panes.get(tab)?.view.focus();
  }

  /** 表示中の領域の、行と列の数を合わせる。境界の移動の間は、離すまで待つ。 */
  private fit(): void {
    if (this.dragging) return;
    for (const pane of this.panes.values()) if (!pane.element.hidden) pane.fit();
  }

  /** 幅と高さの割合を反映する。 */
  private place(): void {
    const { panes, col_ratio, row_ratio } = this.workspace.project?.layout ?? { panes: [], col_ratio: 0.5, row_ratio: 0.5 };
    const tracks = (ratio: number, split: boolean) => (split ? `${ratio}fr ${1 - ratio}fr` : "1fr");
    this.host.style.gap = "1px";
    this.host.style.gridTemplateColumns = tracks(col_ratio, panes.length > 1);
    this.host.style.gridTemplateRows = tracks(row_ratio, panes.length > 2);
    const { col_ratio: column, row_ratio: row } = this.dividers;
    column.hidden = panes.length < 2;
    column.style.left = `${col_ratio * 100}%`;
    // 3分割の下の段は、横長の1つだけ
    column.style.bottom = panes.length === 3 ? `${(1 - row_ratio) * 100}%` : "";
    row.hidden = panes.length < 3;
    row.style.top = `${row_ratio * 100}%`;
    this.cross.hidden = row.hidden;
    this.cross.style.left = column.style.left;
    this.cross.style.top = row.style.top;
  }

  private divider(kind: "v" | "h" | "c", sides: Side[]): HTMLElement {
    const divider = el("div", { class: `div ${kind}`, hidden: true });
    divider.addEventListener("pointerdown", (event) => {
      if (event.button !== 0) return;
      event.preventDefault();
      this.dragging = true;
      const stop = new AbortController();
      const move = ({ clientX, clientY }: PointerEvent) => {
        const { left, top, width, height } = this.host.getBoundingClientRect();
        const ratios = { col_ratio: (clientX - left) / width, row_ratio: (clientY - top) / height };
        for (const side of sides) this.workspace.setRatio(side, ratios[side]);
        this.place();
      };
      const end = () => {
        stop.abort();
        this.dragging = false;
        this.actions.changed();
      };
      // 速く動かして境界から外れても、続けて受け取る
      window.addEventListener("pointermove", move, { signal: stop.signal });
      window.addEventListener("pointerup", end, { signal: stop.signal });
      window.addEventListener("pointercancel", end, { signal: stop.signal });
    });
    return divider;
  }
}
