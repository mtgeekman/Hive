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
  test: { environment: "jsdom", setupFiles: ["src/test-setup.ts"] },
});
