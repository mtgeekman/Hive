import "@fontsource/space-grotesk/latin-500.css";
import "@fontsource/space-grotesk/latin-600.css";
import "@fontsource/ibm-plex-sans/latin-400.css";
import "@fontsource/ibm-plex-sans/latin-500.css";
import "@fontsource/ibm-plex-sans/latin-600.css";
import "@fontsource/ibm-plex-mono/latin-400.css";
import "@fontsource/ibm-plex-mono/latin-500.css";
import "@fontsource/atkinson-hyperlegible/latin-400.css";
import "@fontsource/atkinson-hyperlegible/latin-400-italic.css";
import "@fontsource/atkinson-hyperlegible/latin-700.css";
import "./theme.css";
import { invoke } from "@tauri-apps/api/core";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { inTauri, setIpc } from "./ipc";

// For the launch bench's breakdown: the page's script has loaded and its modules have run.
performance.mark("hive-script");

async function boot() {
  // `npm run dev` in a plain browser has no shell to talk to: preview against the fake.
  if (import.meta.env.DEV && !inTauri()) {
    const { createFake } = await import("./fake");
    const fake = createFake({ autoReply: true });
    fake.projectFiles = {
      "": [
        { name: "crates", kind: "folder" },
        { name: "ui", kind: "folder" },
        { name: "linked", kind: "link" },
        { name: "Cargo.toml", kind: "file" },
        { name: "README.md", kind: "file" },
      ],
      crates: [{ name: "lib.rs", kind: "file" }],
      ui: [{ name: "main.tsx", kind: "file" }],
    };
    setIpc(fake);
  }
  const root = document.getElementById("root");
  if (!root) throw new Error("index.html has no #root element");
  createRoot(root).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
  if (inTauri() && (await invoke<boolean>("bench_mode"))) {
    const { runBench } = await import("./bench");
    await runBench();
  }
}

void boot();
