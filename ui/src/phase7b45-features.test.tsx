// Phase 7b.45, t552 (the user's request of 2026-12-04): the notes, the commands, the git pane and
// the preview each have a Settings switch, on by default; off, the feature's buttons and panes
// are gone (and core serves new sessions none of its tools). The commands keep working with the
// notes off (the user's choice).

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { SettingsPage } from "./chrome/Settings";
import { createFake, type Fake } from "./fake";
import type { Features } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const ALL: Features = { notes: true, commands: true, git: true, preview: true, inbox: true };

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(cleanup);

async function chatWith(features: Features) {
  fake.settingsState = { ...fake.settingsState, features };
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
  await screen.findByRole("button", { name: /^Active agents/ });
}

const button = (name: string) => screen.queryAllByRole("button", { name: new RegExp(`^${name}`) })[0] ?? null;

describe("the features' switches", () => {
  test("all on: every button shows", async () => {
    await chatWith(ALL);
    for (const name of ["Notes", "Commands", "Git", "Preview"]) expect(button(name), name).not.toBeNull();
  });

  test("each off takes its own button, and only its own", async () => {
    await chatWith({ ...ALL, notes: false });
    expect(button("Notes")).toBeNull();
    expect(button("Commands")).not.toBeNull();
    cleanup();
    useHive.setState(initial, true);
    await chatWith({ ...ALL, commands: false, git: false, preview: false });
    expect(button("Commands")).toBeNull();
    expect(button("Git")).toBeNull();
    expect(button("Preview")).toBeNull();
    expect(button("Notes")).not.toBeNull();
  });

  test("a pane left open goes with its switch", async () => {
    await chatWith(ALL);
    act(() => useHive.getState().setPreviewOpen(true));
    await waitFor(() => expect(document.querySelector(".preview-pane, [aria-label='Preview']")).not.toBeNull());
    act(() => useHive.setState({ settings: { ...useHive.getState().settings!, features: { ...ALL, preview: false } } }));
    await waitFor(() => expect(document.querySelector(".preview-pane, [aria-label='Preview']")).toBeNull());
  });

  test("Settings holds the four, under Features", async () => {
    const settings = await fake.settings();
    act(() => useHive.setState({ settings, settingsSection: "features" }));
    render(<SettingsPage />);
    const box = screen.getByRole("checkbox", { name: /^Git/ });
    expect((box as HTMLInputElement).checked).toBe(true);
    fireEvent.click(box);
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith("setFeatures") && c.includes('"git":false'))).toBe(true));
    for (const name of [/^Notes/, /^Commands/, /^Preview/]) expect(screen.getByRole("checkbox", { name })).toBeDefined();
  });
});
