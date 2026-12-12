// Phase 7b.47 t635 (the user's item of 2026-12-05, choices of 2026-12-12): prompt suggestions. With
// the Settings switch on, core keeps the CLI's suggested next prompt after a turn (probe p55); the
// empty message box shows it in grey, Tab takes it for Enter to send, and it goes once the user
// types, a turn runs or a card waits.

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { Composer } from "./chat/Composer";
import { SUGGESTION_HINT } from "./chat/live";
import { SettingsPage } from "./chrome/Settings";
import { createFake, type Fake } from "./fake";
import type { LiveState } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  act(() => useHive.setState({ settings: fake.settingsState }));
});

afterEach(cleanup);

// The composer keeps typed text per session for the run (`typed`), so each render takes a new one.
let n = 0;
let SESSION = "s0";

function liveWith(more: Partial<LiveState>) {
  SESSION = `s${++n}`;
  act(() => useHive.getState().newSession("E:/p", "E:/p"));
  const base = { session: SESSION, process: { kind: "live", pid: 7 }, turn: { kind: "idle" }, cards: [], sites: [], proposals: [], elicitations: [], agentCards: [], spendUsd: 0, sent: [], decisions: [], jobs: [], foreground: [], agents: [] };
  act(() => useHive.setState({ live: { [SESSION]: { ...base, ...more } as unknown as LiveState } }));
}

const box = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;

describe("7b.47 t635: a suggested next prompt", () => {
  test("shows in grey in the empty box, and Tab takes it for Enter to send", () => {
    liveWith({ suggestion: "start with step 1" });
    render(<Composer session={SESSION} />);
    expect(box().placeholder).toBe(`start with step 1${SUGGESTION_HINT}`);
    expect(box().value).toBe("");
    fireEvent.keyDown(box(), { key: "Tab" });
    expect(box().value).toBe("start with step 1");
  });

  test("Tab does nothing to text already typed, and Shift+Tab never takes it", () => {
    liveWith({ suggestion: "start with step 1" });
    render(<Composer session={SESSION} />);
    fireEvent.keyDown(box(), { key: "Tab", shiftKey: true });
    expect(box().value).toBe("");
    fireEvent.change(box(), { target: { value: "my own" } });
    fireEvent.keyDown(box(), { key: "Tab" });
    expect(box().value).toBe("my own");
  });

  test("none while a turn runs or a card waits, and none without one", () => {
    liveWith({ suggestion: "start with step 1", turn: { kind: "working", sinceMs: 0 } });
    render(<Composer session={SESSION} />);
    expect(box().placeholder).not.toContain("start with step 1");
    fireEvent.keyDown(box(), { key: "Tab" });
    expect(box().value).toBe("");
    cleanup();
    liveWith({ suggestion: "start with step 1", cards: [{} as never] });
    render(<Composer session={SESSION} />);
    expect(box().placeholder).toBe("Reply, or answer the request above");
    cleanup();
    liveWith({});
    render(<Composer session={SESSION} />);
    expect(box().placeholder).toBe("Reply to Claude");
  });

  test("the Settings switch is off until turned on, and saved", () => {
    useHive.setState({ settingsSection: "sessions" });
    render(<SettingsPage />);
    const toggle = screen.getByLabelText<HTMLInputElement>("Suggest a next prompt");
    expect(toggle.checked).toBe(false);
    fireEvent.click(toggle);
    expect(fake.calls).toContain("setPromptSuggestions true");
    expect(useHive.getState().settings?.promptSuggestions).toBe(true);
  });
});
