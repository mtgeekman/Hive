/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// The dev server serves `tauri dev` and the plain-browser preview (`npm run dev`, against the
// fake backend); built files are served by Tauri itself.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { host: "127.0.0.1", port: 1420, strictPort: true },
  build: { target: "es2022" },
  // A test that opens a session in the whole app takes about a second alone and up to 5 s with
  // the full suite running in parallel, vitest's default limit: 15 s keeps the margin (decided
  // 2026-10-25, when one flaked about one run in three). A test that hangs still fails.
  // Vitest gives a test an empty string for a stylesheet unless it is listed here; theme.css is
  // read as text by the guard that keeps the conversation's default ground equal to the app's
  // (review RV9), and no test imports it otherwise.
  test: { environment: "jsdom", setupFiles: ["src/test-setup.ts"], testTimeout: 15_000, css: { include: [/theme\.css/] } },
});
