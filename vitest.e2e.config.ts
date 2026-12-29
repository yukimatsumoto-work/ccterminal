import { defineConfig } from "vitest/config";

// 実物のアプリを動かすため、1ファイルずつ順に実行する
export default defineConfig({
  test: {
    environment: "node",
    include: ["tests/e2e/**/*.e2e.ts"],
    exclude: ["node_modules/**", "prototype/**"],
    fileParallelism: false,
    testTimeout: 60_000,
    hookTimeout: 60_000,
  },
});
