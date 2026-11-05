/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// The dev server serves `tauri dev` and the plain-browser preview (`npm run dev`, against the
// fake backend); built files are served by Tauri itself.
export default defineConfig(({ mode }) => ({
  plugins: [react()],
  clearScreen: false,
  // Under test only (vitest runs in mode "test"), the shell's source folder may be read too: the
  // tests evaluate its preview page script as the shell does (7b.6 review findings 2 and 8). Vite
  // matches a single allowed file without its `?raw`, so the folder is named; the dev server reads
  // `ui/` only. Both paths resolve against `ui/`: the project has no Node types, so no `process`.
  server: {
    host: "127.0.0.1",
    port: 1420,
    strictPort: true,
    fs: mode === "test" ? { allow: [".", "../src-tauri/src"] } : undefined,
  },
  build: { target: "es2022" },
  // A test that opens a session in the whole app takes about a second alone and up to 5 s with
  // the full suite running in parallel, vitest's default limit: 15 s keeps the margin (decided
  // 2026-10-25, when one flaked about one run in three). A test that hangs still fails.
  // Vitest gives a test an empty string for a stylesheet unless it is listed here; theme.css is
  // read as text by the guard that keeps the conversation's default ground equal to the app's
  // (review RV9), chat.css by 7b.9's guards on the tab strip's and the preview pane's rules, and
  // notes.css by 7b.18's on the CLAUDE.md pane's, live.css by 7b.21's on the proposal diff's
  // background, and no test imports them otherwise.
  test: { environment: "jsdom", setupFiles: ["src/test-setup.ts"], testTimeout: 15_000, css: { include: [/(theme|chat|notes|live)\.css/] } },
}));
