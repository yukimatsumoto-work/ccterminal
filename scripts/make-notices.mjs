// 同梱する部品のライセンス文を集め、src-tauri/THIRD-PARTY-NOTICES.txt を作る。
// `--check` を付けると、書き込まずに、今の部品の内容と一致するかだけを確認する。
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const ROOT = resolve(import.meta.dirname, "..");
const OUTPUT = join(ROOT, "src-tauri/THIRD-PARTY-NOTICES.txt");

const mit = (copyright) => `MIT License

${copyright}

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.`;

const WEBVIEW2 = `Copyright (C) Microsoft Corporation. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

   * Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
   * Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following disclaimer
in the documentation and/or other materials provided with the
distribution.
   * The name of Microsoft Corporation, or the names of its contributors
may not be used to endorse or promote products derived from this
software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.`;

/** 配布物にライセンス文がない Rust の部品。文の写し元の部品名、または文。 */
const WITHOUT_TEXT = {
  "alloc-stdlib": { from: "alloc-no-stdlib" },
  selectors: { from: "cssparser" },
  "webview2-com": { text: mit("Copyright (c) 2021 Bill Avery") },
  "webview2-com-sys": { text: mit("Copyright (c) 2021 Bill Avery") },
};

const NAMES = /^(licen[sc]e|copying|notice|unlicense|copyright)/i;

/** フォルダの直下にあるライセンス文。 */
function texts(folder) {
  return readdirSync(folder)
    .filter((name) => NAMES.test(name) && statSync(join(folder, name)).isFile())
    .sort()
    .map((name) => readFileSync(join(folder, name), "utf8"));
}

/** 実行ファイルに入る Rust の部品。ビルドのときだけ使うものは除く。 */
function crates() {
  const args = ["metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"];
  const manifest = join(ROOT, "src-tauri/Cargo.toml");
  const output = execFileSync("cargo", [...args, "--manifest-path", manifest], { maxBuffer: 1 << 28 });
  const { packages, resolve: graph } = JSON.parse(output);
  const byId = new Map(packages.map((item) => [item.id, item]));
  const nodes = new Map(graph.nodes.map((node) => [node.id, node]));
  const seen = new Set();
  const rest = [graph.root];
  while (rest.length > 0) {
    const id = rest.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    for (const { pkg, dep_kinds } of nodes.get(id).deps) {
      const macro = byId.get(pkg).targets.some(({ kind }) => kind.includes("proc-macro"));
      if (!macro && dep_kinds.some(({ kind }) => kind === null)) rest.push(pkg);
    }
  }
  seen.delete(graph.root);
  const found = [...seen].map((id) => byId.get(id));
  const folder = (item) => dirname(item.manifest_path);
  return found.map((item) => {
    let own = texts(folder(item));
    if (own.length === 0) {
      const other = WITHOUT_TEXT[item.name];
      const source = other?.from && found.find(({ name, license }) => name === other.from && license === item.license);
      own = source ? texts(folder(source)) : other?.text ? [other.text] : [];
    }
    if (own.length === 0) throw new Error(`ライセンス文なし: ${item.name} ${item.version}（${item.license}）`);
    const url = `https://crates.io/crates/${item.name}/${item.version}`;
    return { name: item.name, version: item.version, license: item.license, url, texts: own };
  });
}

/** 画面に入る部品。 */
function modules() {
  const { dependencies } = JSON.parse(readFileSync(join(ROOT, "package.json"), "utf8"));
  return Object.keys(dependencies).map((name) => {
    const folder = join(ROOT, "node_modules", name);
    const { version, license } = JSON.parse(readFileSync(join(folder, "package.json"), "utf8"));
    const own = texts(folder);
    if (own.length === 0) throw new Error(`ライセンス文なし: ${name} ${version}`);
    return { name, version, license, url: `https://www.npmjs.com/package/${name}/v/${version}`, texts: own };
  });
}

const conpty = readFileSync(join(ROOT, "scripts/fetch-conpty.ps1"), "utf8").match(/\$version = '([^']+)'/)[1];
const others = [
  {
    name: "Microsoft.Windows.Console.ConPTY（conpty.dll、OpenConsole.exe）",
    version: conpty,
    license: "MIT",
    url: "https://github.com/microsoft/terminal（含まれる第三者の部品の表示: 同じ場所の NOTICE.md）",
    texts: [mit("Copyright (c) Microsoft Corporation. All rights reserved.")],
  },
  {
    name: "Microsoft Edge WebView2 Loader",
    version: "webview2-com-sys に同梱の版",
    license: "BSD-3-Clause 形式",
    url: "https://www.nuget.org/packages/Microsoft.Web.WebView2",
    texts: [WEBVIEW2],
  },
  {
    name: "Rust 標準ライブラリ",
    version: "ビルドに使った版",
    license: "MIT OR Apache-2.0",
    url: "https://github.com/rust-lang/rust",
    texts: [mit("Copyright (c) The Rust Project Contributors")],
  },
];

const order = (a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : a.version < b.version ? -1 : 1);
const items = [...others, ...modules().sort(order), ...crates().sort(order)];

// 同じ文は1回だけ載せ、番号で示す
const numbers = new Map();
const bodies = [];
for (const item of items) {
  item.numbers = item.texts.map((text) => {
    const body = text.replace(/^\uFEFF/, "").replace(/\r\n?/g, "\n").replace(/[ \t]+$/gm, "").trim();
    const key = body.replace(/\s+/g, " ");
    if (!numbers.has(key)) numbers.set(key, bodies.push(body));
    return numbers.get(key);
  });
}
const line = "=".repeat(78);
const content = [
  "ccterminal に含まれる第三者の部品とライセンス",
  "",
  `部品 ${items.length}件、ライセンス文 ${bodies.length}件。各部品の末尾の番号は、後半のライセンス文の番号です。`,
  "MPL-2.0 の部品は変更せずに使用しており、ソースコードは各部品の URL から入手できます。",
  "",
  line,
  "部品の一覧",
  line,
  ...items.flatMap(({ name, version, license, url, numbers }) => [
    "",
    `${name} ${version}`,
    `  ライセンス: ${license}（文 ${[...new Set(numbers)].join("、")}）`,
    `  ${url}`,
  ]),
  ...bodies.flatMap((body, at) => ["", line, `ライセンス文 ${at + 1}`, line, "", body]),
  "",
].join("\n");

const summary = `部品 ${items.length}件、ライセンス文 ${bodies.length}件`;
if (process.argv.includes("--check")) {
  const saved = existsSync(OUTPUT) ? readFileSync(OUTPUT, "utf8").replace(/\r\n/g, "\n") : null;
  if (saved !== content) {
    console.error("ライセンス表示が、今の部品と一致しない。node scripts/make-notices.mjs で作り直す");
    process.exit(1);
  }
  console.log(`ライセンス表示: 一致（${summary}）`);
} else {
  writeFileSync(OUTPUT, content);
  console.log(`作成: ${summary}`);
}
