// 状態を受け取れないセッションがあるときの帯と、その詳細。
import { showDialog } from "./dialogs";
import { el, icon, mark } from "./frame";
import { bandDetail, bandText } from "./text";
import type { Workspace } from "./workspace";

export class Band {
  private readonly text = el("span");

  constructor(
    private readonly host: HTMLElement,
    private readonly workspace: Workspace,
  ) {
    const detail = el("button", { class: "btn" }, "詳細");
    detail.addEventListener("click", () => void this.showDetail());
    const close = el("button", { class: "x", "aria-label": "案内を閉じる", title: "案内を閉じる" }, icon("close"));
    close.addEventListener("click", () => {
      workspace.dismissBand();
      this.render();
    });
    host.replaceChildren(mark("none"), this.text, detail, close);
  }

  render(): void {
    const { old, late } = this.workspace.unavailable();
    this.host.hidden = !this.workspace.bandVisible;
    const text = bandText(old + late);
    // 同じ文のときに書き換えると、読み上げが繰り返される
    if (this.text.textContent !== text) this.text.textContent = text;
  }

  private showDetail(): Promise<boolean> {
    const { title, items, ok } = bandDetail(this.workspace.unavailable());
    const body = items.flatMap(({ heading, body }) => {
      const parts = body.split(/(claude update)/).map((part, at) => (at % 2 ? el("code", {}, part) : part));
      return [el("h3", {}, heading), el("p", {}, ...parts)];
    });
    return showDialog({ title, body, ok });
  }
}
