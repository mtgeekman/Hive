// Phase 7b.47 t721 (the user's item of 2026-12-10, choices of 2026-12-10 and 2026-12-12): auto
// compact while idle. Core compacts a running session idle past the minutes set with its last
// reply past its engine's mark; the compaction's row reads "(automatic, after N minutes idle)",
// from the live state this run and from Settings after a restart. Settings sets it, off by default.

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { ItemRow } from "./chat/ItemRow";
import { SettingsPage } from "./chrome/Settings";
import { createFake, type Fake } from "./fake";
import type { Item, LiveState } from "./generated/core";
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

const compaction = (id: string, trigger: string | null): Item => ({
  id,
  pos: 0,
  time: null,
  abandoned: false,
  body: { kind: "compaction", trigger, summary: null },
});

const head = () => screen.getByRole("button", { name: /Conversation compacted/ }).textContent;

describe("7b.47 t721: an automatic compaction's row", () => {
  test("reads automatic, with the minutes idle, while the session runs", () => {
    act(() => useHive.setState({ live: { s: { session: "s", autoCompacted: { "compaction:u1": 10 } } as unknown as LiveState } }));
    render(<ItemRow session="s" root={null} item={compaction("compaction:u1", "manual")} />);
    expect(head()).toBe("Conversation compacted (automatic, after 10 minutes idle)");
  });

  test("keeps its tag after a restart, from Settings", () => {
    act(() => useHive.setState({ settings: { ...fake.settingsState, autoCompactions: { t: { "codex:c1": 15 } } } }));
    render(<ItemRow session="t" root={null} item={compaction("codex:c1", null)} />);
    expect(head()).toBe("Conversation compacted (automatic, after 15 minutes idle)");
  });

  test("the user's own keeps the CLI's word, and Codex's none", () => {
    act(() => useHive.setState({ live: { s: { session: "s", autoCompacted: { "compaction:other": 10 } } as unknown as LiveState } }));
    render(<ItemRow session="s" root={null} item={compaction("compaction:u1", "manual")} />);
    expect(head()).toBe("Conversation compacted (manual)");
    cleanup();
    render(<ItemRow session="s" root={null} item={compaction("codex:c2", null)} />);
    expect(head()).toBe("Conversation compacted");
  });
});

describe("7b.47 t721: Settings", () => {
  test("off at 10 minutes, 200k and 180k; each change goes to core whole", () => {
    useHive.setState({ settingsSection: "sessions" });
    render(<SettingsPage />);
    const on = screen.getByLabelText<HTMLInputElement>("Compact an idle session");
    const minutes = screen.getByLabelText<HTMLSelectElement>("After how many minutes idle");
    const claude = screen.getByLabelText<HTMLSelectElement>("Claude's mark");
    const codex = screen.getByLabelText<HTMLSelectElement>("Codex's mark");
    expect([on.checked, minutes.value, claude.value, codex.value]).toEqual([false, "10", "200000", "180000"]);
    expect([minutes.disabled, claude.disabled, codex.disabled]).toEqual([true, true, true]);
    expect([...minutes.options].map((o) => Number(o.value))).toEqual([5, 10, 15, 20, 25]);
    fireEvent.click(on);
    expect(fake.calls).toContain(`setAutoCompact ${JSON.stringify({ on: true, idleMinutes: 10, claudeAt: 200000, codexAt: 180000 })}`);
    fireEvent.change(minutes, { target: { value: "15" } });
    fireEvent.change(codex, { target: { value: "150000" } });
    expect(fake.calls).toContain(`setAutoCompact ${JSON.stringify({ on: true, idleMinutes: 15, claudeAt: 200000, codexAt: 150000 })}`);
    fireEvent.change(claude, { target: { value: "300000" } });
    expect(fake.calls).toContain(`setAutoCompact ${JSON.stringify({ on: true, idleMinutes: 15, claudeAt: 300000, codexAt: 150000 })}`);
    expect(useHive.getState().settings?.autoCompact).toEqual({ on: true, idleMinutes: 15, claudeAt: 300000, codexAt: 150000 });
  });

  test("the minutes offered stay under the warm pool's 30, keeping one set another way", () => {
    act(() => useHive.setState({ settings: { ...fake.settingsState, autoCompact: { on: true, idleMinutes: 7, claudeAt: 200000, codexAt: 180000 } }, settingsSection: "sessions" }));
    render(<SettingsPage />);
    const offered = [...screen.getByLabelText<HTMLSelectElement>("After how many minutes idle").options].map((o) => Number(o.value));
    expect(offered).toEqual([5, 7, 10, 15, 20, 25]);
  });
});
