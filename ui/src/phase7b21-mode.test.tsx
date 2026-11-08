// Phase 7b.21 item 210: the permission mode persists. A resumed session starts in the mode its
// transcript last recorded (the facts' `mode`), and the picker shows it; a pick overrides it. A new
// session starts in the default mode set on the Settings page.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { SettingsPage } from "./chrome/Settings";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(cleanup);

/** Opens cinder's newest session (no process up) with its transcript recording `mode`. */
async function openRecording(mode: string | null) {
  const facts = fake.facts.bind(fake);
  fake.facts = async (session) => ({ ...(await facts(session)), mode });
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByRole("region", { name: "Conversation" });
  const picker = screen.getByRole("combobox", { name: "Permission mode" }) as HTMLSelectElement;
  return picker;
}

async function send(text: string) {
  const box = screen.getByRole("textbox", { name: /message/i });
  fireEvent.change(box, { target: { value: text } });
  fireEvent.keyDown(box, { key: "Enter" });
  await waitFor(() => expect(fake.calls.some((c) => c.startsWith("send cinder-s0"))).toBe(true));
}

describe("item 210: a resumed session's mode", () => {
  test("is the one its transcript recorded, shown and started in", async () => {
    const picker = await openRecording("auto");
    await waitFor(() => expect(picker.value).toBe("auto"));
    await send("go on");
    await waitFor(() => expect(useHive.getState().live["cinder-s0"]?.mode).toBe("auto"));
  });

  test("a pick overrides it", async () => {
    const picker = await openRecording("auto");
    await waitFor(() => expect(picker.value).toBe("auto"));
    fireEvent.change(picker, { target: { value: "plan" } });
    await send("go on");
    await waitFor(() => expect(useHive.getState().live["cinder-s0"]?.mode).toBe("plan"));
  });

  test("a mode the composer does not offer is left to the CLI", async () => {
    const picker = await openRecording("bypassPermissions");
    expect(picker.value).toBe("default");
    await send("go on");
    // The fake starts a process given no mode in "default", as the CLI does.
    await waitFor(() => expect(useHive.getState().live["cinder-s0"]?.mode).toBe("default"));
  });

  test("with none recorded it is the CLI's own", async () => {
    const picker = await openRecording(null);
    expect(picker.value).toBe("default");
  });
});

describe("item 210: a default mode for new sessions", () => {
  test("a new session starts in it, shown as its choice", () => {
    act(() => useHive.setState({ settings: { ...fake.settingsState, defaultMode: "acceptEdits" } }));
    act(() => useHive.getState().newSession("E:/p", "E:/p"));
    expect(Object.values(useHive.getState().choices)).toContainEqual(expect.objectContaining({ mode: "acceptEdits" }));
  });

  test("the settings page sets it, and The CLI's default clears it", async () => {
    act(() => useHive.setState({ settings: fake.settingsState }));
    useHive.setState({ settingsSection: "sessions" });
    render(<SettingsPage />);
    const section = screen.getByRole("region", { name: "New sessions" });
    const mode = within(section).getByRole("combobox", { name: "Permission mode" }) as HTMLSelectElement;
    expect([...mode.options].map((o) => o.textContent)).toEqual(["The CLI's default", "Ask before acting", "Accept edits", "Plan only", "Auto"]);
    fireEvent.change(mode, { target: { value: "auto" } });
    await waitFor(() => expect(fake.calls).toContain("setDefaultMode auto"));
    await waitFor(() => expect(mode.value).toBe("auto"));
    fireEvent.change(mode, { target: { value: "" } });
    await waitFor(() => expect(fake.calls).toContain("setDefaultMode null"));
  });
});
