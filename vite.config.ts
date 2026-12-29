import { defineConfig } from "vitest/config";

export default defineConfig({
  clearScreen: false,
  server: { port: 5173, strictPort: true, watch: { ignored: ["**/src-tauri/**", "**/prototype/**"] } },
  build: { target: "chrome120", outDir: "dist", emptyOutDir: true },
  test: { environment: "jsdom", include: ["tests/ui/**/*.test.ts"] },
});
