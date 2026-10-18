// Runs the Tauri CLI for this repo. The CLI looks for tauri.conf.json below the current
// folder, and src-tauri is a sibling of ui/, so both paths are given to it explicitly.
import { fileURLToPath } from "node:url";
import { run } from "@tauri-apps/cli";

process.env.TAURI_APP_PATH = fileURLToPath(new URL("../../src-tauri", import.meta.url));
process.env.TAURI_FRONTEND_PATH = fileURLToPath(new URL("..", import.meta.url));

try {
  await run(process.argv.slice(2), "npm run tauri --");
} catch (error) {
  console.error(error instanceof Error ? error.message : error);
  process.exitCode = 1;
}
