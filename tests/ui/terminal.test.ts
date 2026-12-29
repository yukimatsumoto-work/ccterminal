import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { TerminalView } from "../../src/terminal";

let view: TerminalView;
let port: {
  write: ReturnType<typeof vi.fn<(data: string) => Promise<unknown>>>;
  ack: ReturnType<typeof vi.fn<() => void>>;
  resize: ReturnType<typeof vi.fn<(cols: number, rows: number) => void>>;
};

beforeAll(() => {
  // jsdom にない機能
  window.matchMedia ??= () =>
    ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} }) as never;
});

beforeEach(() => {
  const host = document.body.appendChild(document.createElement("div"));
  port = { write: vi.fn(async () => {}), ack: vi.fn(), resize: vi.fn() };
  view = new TerminalView(host, port);
});

afterEach(() => {
  view.dispose();
  document.body.replaceChildren();
});

const bytes = (text: string) => new TextEncoder().encode(text);
const shown = () => new Promise<void>((done) => view.terminal.write("", done));
const settled = () => new Promise((done) => setTimeout(done));
const sent = () => port.write.mock.calls.map(([data]) => data);

/** キーを押す。ブラウザの標準の動きが残っているときは true。 */
function press(key: string, options: KeyboardEventInit = {}): boolean {
  const keyCode = key.toUpperCase().charCodeAt(0);
  const event = new KeyboardEvent("keydown", { key, keyCode, bubbles: true, cancelable: true, ...options });
  return view.terminal.textarea!.dispatchEvent(event);
}

test("ack_after_write", async () => {
  view.output(bytes("貸出一覧"));
  // 受け取っただけでは、完了を知らせない
  expect(port.ack).not.toHaveBeenCalled();
  await shown();
  expect(port.ack).toHaveBeenCalledTimes(1);
  expect(view.terminal.buffer.active.getLine(0)?.translateToString(true)).toBe("貸出一覧");

  // 文字の途中で分かれて届いても、正しく表示する
  const [first, second] = [bytes("備品").slice(0, 4), bytes("備品").slice(4)];
  view.output(bytes("\r\n"));
  view.output(first);
  view.output(second);
  await shown();
  expect(port.ack).toHaveBeenCalledTimes(4);
  expect(view.terminal.buffer.active.getLine(1)?.translateToString(true)).toBe("備品");
});

test("scrollback_9001", async () => {
  view.output(bytes(Array.from({ length: 9500 }, (_, at) => `${at}行`).join("\r\n")));
  await shown();
  const buffer = view.terminal.buffer.active;
  expect(buffer.baseY).toBe(9001);
  expect(buffer.length).toBe(9001 + view.terminal.rows);
  expect(buffer.getLine(buffer.length - 1)?.translateToString(true)).toBe("9499行");
});

test("ctrl_c_copy_or_interrupt", async () => {
  view.output(bytes("貸出一覧"));
  await shown();
  // 選択なしは中断
  expect(press("c", { ctrlKey: true })).toBe(false);
  expect(sent()).toEqual(["\x03"]);

  // 選択中はコピー。中断は送らない
  view.terminal.select(0, 0, 4);
  expect(press("c", { ctrlKey: true })).toBe(true);
  const setData = vi.fn();
  const copy = Object.assign(new Event("copy", { bubbles: true, cancelable: true }), { clipboardData: { setData } });
  view.terminal.textarea!.dispatchEvent(copy);
  expect(setData).toHaveBeenCalledWith("text/plain", "貸出");
  expect(sent()).toEqual(["\x03"]);

  // コピーの後は、次の Ctrl+C が中断になる
  await settled();
  expect(view.terminal.hasSelection()).toBe(false);
  press("C", { ctrlKey: true });
  expect(sent()).toEqual(["\x03", "\x03"]);
});

test("ctrl_v_pastes", () => {
  expect(press("v", { ctrlKey: true })).toBe(true);
  expect(sent()).toEqual([]);
  const paste = Object.assign(new Event("paste", { bubbles: true, cancelable: true }), {
    clipboardData: { getData: () => "1行目\r\n2行目" },
  });
  view.terminal.textarea!.dispatchEvent(paste);
  expect(sent()).toEqual(["1行目\r2行目"]);
});

/** 貼り付ける。文字以外を貼り付けるときは、空の文字にする。 */
function paste(text: string): void {
  const event = Object.assign(new Event("paste", { bubbles: true, cancelable: true }), {
    clipboardData: { getData: () => text },
  });
  view.terminal.textarea!.dispatchEvent(event);
}

test("paste_drops_controls", async () => {
  // 貼り付けの範囲を、印で囲んで送る状態
  view.output(bytes("\x1b[?2004h"));
  await shown();
  const wrapped = (text: string) => `\x1b[200~${text}\x1b[201~`;
  // 終わりの印を含む文字を貼り付けても、範囲の外には出ない
  paste("見える文\x1b[201~隠れた指示\r\n");
  paste("\x9b201~a\x00b\x7fc\u0085d");
  // 改行、タブ、画像の貼り付けは、そのまま
  paste("1行目\r\n\t2行目 🗂");
  paste("");
  await settled();
  expect(sent().join("")).toBe(
    [wrapped("見える文[201~隠れた指示\r"), wrapped("201~abcd"), wrapped("1行目\r\t2行目 🗂"), wrapped("")].join(""),
  );
  port.write.mockClear();
  // 取り除くと何も残らないときは、送らない
  paste("\x1b");
  await settled();
  expect(sent()).toEqual([]);
});

test("input_keeps_order", async () => {
  const waiting: (() => void)[] = [];
  port.write.mockImplementation(() => new Promise<void>((done) => waiting.push(done)));
  for (const data of ["あ", "い", "う"]) view.input(data);
  expect(sent()).toEqual(["あ"]);
  waiting[0]!();
  await settled();
  expect(sent()).toEqual(["あ", "いう"]);
  waiting[1]!();
  await settled();

  // 終了後に送れなかった分は捨て、開き直した後は送る
  port.write.mockReset().mockRejectedValueOnce("session_ended").mockResolvedValue(undefined);
  view.input("え");
  view.input("お");
  await settled();
  expect(sent()).toEqual(["え"]);
  view.input("か");
  expect(sent()).toEqual(["え", "か"]);
});

test("ended_session_ignores_keys", () => {
  view.setAlive(false);
  press("Enter", { keyCode: 13 });
  expect(sent()).toEqual([]);
  view.setAlive(true);
  press("Enter", { keyCode: 13 });
  expect(sent()).toEqual(["\r"]);
});

test("resize_is_reported", () => {
  view.terminal.resize(100, 30);
  expect(port.resize).toHaveBeenCalledExactlyOnceWith(100, 30);
  // 表示していない間（大きさ0）は変えない
  view.fit();
  expect(port.resize).toHaveBeenCalledTimes(1);
});
