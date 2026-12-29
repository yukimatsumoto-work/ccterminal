import { defineConfig } from "vitest/config";

// 実物の Claude Code を使う試験は、ファイル名を指定したときだけ実行する
const real = process.argv.some((name) => name.endsWith("real.e2e.ts"));

// 実物のアプリを動かすため、1ファイルずつ順に実行する
export default defineConfig({
  test: {
    environment: "node",
    include: ["tests/e2e/**/*.e2e.ts"],
    exclude: ["node_modules/**", "prototype/**", ...(real ? [] : ["tests/e2e/real.e2e.ts"])],
    fileParallelism: false,
    testTimeout: real ? 240_000 : 60_000,
    hookTimeout: 60_000,
  },
});
