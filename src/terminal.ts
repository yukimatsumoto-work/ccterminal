// セッション1つ分のターミナルの表示と入力。
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";

/** ターミナルから Rust への送り先。 */
export interface Port {
  /** 入力した文字の送信。 */
  write(data: string): Promise<unknown>;
  /** 出力1回分の表示の完了。 */
  ack(): void;
  resize(cols: number, rows: number): void;
}

Terminal.strings.promptLabel = "ターミナルの入力欄";

export class TerminalView {
  readonly terminal: Terminal;
  private readonly fitting = new FitAddon();
  private pending = "";
  private sending = false;

  constructor(
    host: HTMLElement,
    private readonly port: Port,
  ) {
    this.terminal = new Terminal({
      scrollback: 9001,
      fontSize: 14,
      fontFamily: '"BIZ UDGothic", "BIZ UDゴシック", "MS Gothic", Consolas, monospace',
      theme: { background: "#101418", foreground: "#E6EAEE", cursor: "#E6EAEE", selectionBackground: "#3A444F" },
      // 新しい版の ConPTY をアプリに含めているため、Windows の版に関係なく同じ値にする
      windowsPty: { backend: "conpty", buildNumber: 26100 },
      // 出力に含まれるリンクは開かない
      linkHandler: { activate: () => {} },
    });
    this.terminal.loadAddon(this.fitting);
    this.terminal.attachCustomKeyEventHandler((event) => this.passes(event));
    this.terminal.onData((data) => this.input(data));
    this.terminal.onResize(({ cols, rows }) => port.resize(cols, rows));
    this.terminal.open(host);
  }

  /** 出力の表示。表示が終わってから完了を知らせ、次の分を受け取る。 */
  output(bytes: Uint8Array): void {
    this.terminal.write(bytes, () => this.port.ack());
  }

  /** 入力の送信。順番を守るため、送信中に届いた分は、終わってからまとめて送る。 */
  input(data: string): void {
    this.pending += data;
    if (!this.sending) void this.send();
  }

  private async send(): Promise<void> {
    this.sending = true;
    try {
      while (this.pending) {
        const data = this.pending;
        this.pending = "";
        await this.port.write(data);
      }
    } catch {
      // Claude Code の終了後は送れない。状態の表示で分かるため、捨てる
      this.pending = "";
    } finally {
      this.sending = false;
    }
  }

  /** Claude Code の終了後は、入力を受け付けない。 */
  setAlive(alive: boolean): void {
    this.terminal.options.disableStdin = !alive;
  }

  /** 表示領域の大きさに合わせる。表示していない間は何もしない。 */
  fit(): void {
    const parent = this.terminal.element?.parentElement;
    if (parent && parent.clientWidth > 0 && parent.clientHeight > 0) this.fitting.fit();
  }

  focus(): void {
    this.terminal.focus();
  }

  dispose(): void {
    this.terminal.dispose();
  }

  /**
   * キーをターミナルに渡すかどうか。渡さないキーは、ブラウザの標準の動きになる。
   * Ctrl+C は、文字の選択中はコピー、選択なしは中断。Ctrl+V は貼り付け。
   */
  private passes(event: KeyboardEvent): boolean {
    if (!event.ctrlKey || event.shiftKey || event.altKey || event.metaKey) return true;
    const key = event.key.toLowerCase();
    if (key === "v") return false;
    if (key !== "c" || !this.terminal.hasSelection()) return true;
    // コピーの後に選択を外し、次の Ctrl+C を中断にする
    if (event.type === "keydown") setTimeout(() => this.terminal.clearSelection());
    return false;
  }
}
