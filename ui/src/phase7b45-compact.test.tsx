// Phase 7b.45, t554 (the user's request of 2026-12-04; a user kept missing the right panel's
// Compact and the tab's mark): past the compact mark, a banner over the session's composer too,
// behind a second Settings switch, off by default. Its Compact sends /compact as the Context row's
// does; Dismiss hides it until the session is under the mark again, as after a compaction.

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { CompactBanner } from "./chat/CompactBanner";
import { SettingsPage } from "./chrome/Settings";
import { createFake, type Fake } from "./fake";
import type { LiveState, SessionFacts } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(async () => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  const settings = await fake.settings();
  act(() => useHive.setState({ settings: { ...settings, compactAt: 400_000, compactBanner: true } }));
});

afterEach(() => cleanup());

const context = (tokens: number) => act(() => useHive.setState({ facts: { s: { context: tokens } as SessionFacts } }));
const idle = () =>
  act(() => useHive.setState({ live: { s: { process: { kind: "live" }, turn: { kind: "idle" } } as unknown as LiveState } }));
const banner = () => screen.queryByRole("status", { name: "Compacting suggested" });

describe("the compact banner", () => {
  test("shows past the mark with the switch on, and Compact sends /compact", () => {
    context(450_000);
    idle();
    render(<CompactBanner session="s" />);
    expect(banner()?.textContent).toContain("past 400k tokens");
    const sent: unknown[][] = [];
    act(() => useHive.setState({ send: async (...args: unknown[]) => (sent.push(args), true) } as never));
    fireEvent.click(screen.getByRole("button", { name: "Compact" }));
    expect(sent).toEqual([["s", "/compact", []]]);
  });

  test("not under the mark, not with the switch off, not with no mark", () => {
    context(300_000);
    const view = render(<CompactBanner session="s" />);
    expect(banner()).toBeNull();
    context(450_000);
    expect(banner()).not.toBeNull();
    act(() => useHive.setState({ settings: { ...useHive.getState().settings!, compactBanner: false } }));
    expect(banner()).toBeNull();
    act(() => useHive.setState({ settings: { ...useHive.getState().settings!, compactBanner: true, compactAt: null } }));
    expect(banner()).toBeNull();
    view.unmount();
  });

  test("Dismiss hides it until the session is under the mark again", () => {
    context(450_000);
    render(<CompactBanner session="s" />);
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(banner()).toBeNull();
    context(480_000);
    expect(banner()).toBeNull();
    context(60_000);
    context(420_000);
    expect(banner()).not.toBeNull();
  });

  test("Compact waits while a turn runs or no process does", () => {
    context(450_000);
    render(<CompactBanner session="s" />);
    expect((screen.getByRole("button", { name: "Compact" }) as HTMLButtonElement).disabled).toBe(true);
  });

  test("its switch in Settings, under Suggest compacting", () => {
    act(() => useHive.setState({ settingsSection: "sessions" }));
    render(<SettingsPage />);
    const box = screen.getByRole("checkbox", { name: /banner over the message box/ });
    expect((box as HTMLInputElement).checked).toBe(true);
    fireEvent.click(box);
    expect(fake.calls).toContain("setCompactBanner false");
  });
});
