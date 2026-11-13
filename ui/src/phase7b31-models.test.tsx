// Phase 7b.31: the pickers' model lists from the CLIs' own caches, refreshed by a live process
// (the user's choice, 2026-11-12, "cache first, live process refreshes"). Claude's come from Claude
// Code's model catalog until a session's process names its own; Codex's from Codex's cache until a
// Codex session's process lists them, which replaces the list for the run.

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { Composer, forgetComposers } from "./chat/Composer";
import { createFake, type Fake, SAMPLE_CODEX } from "./fake";
import type { CodexModels, ModelChoice } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

/** As `model_catalog` reads the 2.1.322 catalog, cut short. */
const CATALOG: ModelChoice[] = [
  { value: "default", label: "Default", description: "The model Claude Code picks for your account", resolved: null, efforts: [] },
  { value: "opus", label: "Opus 5.5", description: null, resolved: "claude-opus-5-5", efforts: ["low", "medium", "high", "xhigh", "max"] },
  { value: "claude-opus-4-8", label: "Opus 4.8", description: null, resolved: "claude-opus-4-8", efforts: ["low", "high"] },
];

let stop: () => void = () => undefined;

// The store's listeners, as the app starts them: the live states and Codex's list come as events.
beforeEach(async () => {
  useHive.setState(initial, true);
  forgetComposers();
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  await act(async () => {
    stop = useHive.getState().start();
  });
});

afterEach(() => {
  stop();
  cleanup();
});

function newDraft(): string {
  let id = "";
  act(() => {
    id = useHive.getState().newSession("E:/p", "E:/p");
  });
  return id;
}

/** Claude's options in the model picker: its group's, or the list after its placeholder when it is the only one. */
function claudeOptions(): (string | null)[] {
  const picker = screen.getByRole("combobox", { name: "Model" });
  const group = picker.querySelector("optgroup[label=Claude]");
  const options = group ? [...group.querySelectorAll("option")] : [...picker.querySelectorAll("option")].slice(1);
  return options.map((o) => o.textContent);
}

describe("Claude's models before a process is warm", () => {
  test("a new draft lists the catalog's models with no process started, then the process's own", async () => {
    fake.claudeCatalog = CATALOG;
    const id = newDraft();
    render(<Composer session={id} />);
    await vi.waitFor(() => expect(claudeOptions()).toEqual(["Default", "Opus 5.5", "Opus 4.8"]));
    expect(fake.calls).toContain("claudeModels");
    expect(fake.calls.some((c) => c.startsWith("warm"))).toBe(false);
    // The box takes the focus: the process warms, and its own list replaces the catalog's.
    await act(async () => {
      fireEvent.focus(screen.getByRole("textbox", { name: "Message" }));
    });
    await vi.waitFor(() => expect(claudeOptions()).toContain("Default (recommended)"));
    expect(claudeOptions()).not.toContain("Opus 4.8");
  });

  test("read once a run, and no catalog leaves the list as before, empty until a process", async () => {
    const id = newDraft();
    render(<Composer session={id} />);
    await vi.waitFor(() => expect(useHive.getState().claudeCatalog).not.toBeNull());
    expect(claudeOptions()).toEqual([]);
    cleanup();
    render(<Composer session={newDraft()} />);
    expect(fake.calls.filter((c) => c === "claudeModels")).toHaveLength(1);
  });

  test("a Codex draft reads no Claude catalog", async () => {
    act(() => {
      useHive.setState({ drafts: {} });
    });
    const id = newDraft();
    act(() => {
      const drafts = useHive.getState().drafts;
      useHive.setState({ drafts: { ...drafts, [id]: { ...drafts[id]!, engine: "codex" } } });
    });
    render(<Composer session={id} />);
    await new Promise((r) => setTimeout(r, 20));
    expect(fake.calls).not.toContain("claudeModels");
  });
});

describe("Codex's list refreshed by a session's process", () => {
  const LIVE: CodexModels = { ...SAMPLE_CODEX, models: SAMPLE_CODEX.models.slice(0, 2), sandboxReady: true };

  test("replaces the cache's, and a read of the cache answered after it does not take it back", async () => {
    let answer: (models: CodexModels) => void = () => undefined;
    fake.codexModels = () => new Promise<CodexModels>((resolve) => (answer = resolve));
    act(() => useHive.getState().loadCodexModels());
    act(() => fake.live.emitCodexModels(LIVE));
    expect(useHive.getState().codexModels).toEqual(LIVE);
    await act(async () => answer(SAMPLE_CODEX));
    expect(useHive.getState().codexModels).toEqual(LIVE);
  });

  test("the picker shows it: the Default preset no longer read-only once the sandbox is ready", async () => {
    const id = newDraft();
    act(() => {
      const drafts = useHive.getState().drafts;
      useHive.setState({ drafts: { ...drafts, [id]: { ...drafts[id]!, engine: "codex" } }, codexModels: SAMPLE_CODEX });
    });
    render(<Composer session={id} />);
    const modes = () => [...screen.getByRole("combobox", { name: "Permission mode" }).querySelectorAll("option")].map((o) => o.textContent);
    expect(modes()).toContain("Default (read-only here)");
    act(() => fake.live.emitCodexModels(LIVE));
    expect(modes()).not.toContain("Default (read-only here)");
  });
});
