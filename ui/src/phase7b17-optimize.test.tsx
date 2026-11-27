// Phase 7b.17, item 165: Optimize on the CLAUDE.md pane asks the session, in words the user can
// change on the settings page, and a shortcut beside it goes to them.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { ClaudeMdDialog, ClaudeMdPane, forgetAway, optimizeBlocked } from "./chrome/ClaudeMd";
import { SettingsPage } from "./chrome/Settings";
import { createFake, type Fake } from "./fake";
import { DEFAULT_OPTIMIZE_PROMPT } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
const PROJECT = "E:/p";
let fake: Fake;

function liveAs(process: string, turn: string) {
  const live = { process: { kind: process }, turn: { kind: turn } };
  act(() => useHive.setState({ live: { s: live } as never }));
}

async function openPane() {
  act(() => useHive.setState({ claudeMdOpen: PROJECT, view: { kind: "session", project: PROJECT, session: "s" } }));
  render(<ClaudeMdPane project={PROJECT} name="p" session="s" />);
  return screen.findByRole("button", { name: "Optimize" });
}

let sent: string[] = [];
const sentText = () => sent.join("\n");

beforeEach(async () => {
  useHive.setState(initial, true);
  forgetAway();
  fake = createFake();
  setIpc(fake);
  fake.settingsState = { ...fake.settingsState, optimizePrompt: null };
  sent = [];
  useHive.setState({
    send: async (_session, text) => {
      sent.push(text);
      return true;
    },
  });
  await act(async () => {
    useHive.setState({ settings: fake.settingsState });
    await Promise.resolve();
  });
});

afterEach(() => cleanup());

describe("when Optimize can ask", () => {
  test("only a running process at rest takes it", () => {
    expect(optimizeBlocked({ process: { kind: "live" }, turn: { kind: "idle" } })).toBeNull();
    expect(optimizeBlocked({ process: { kind: "live" }, turn: { kind: "working" } })).toMatch(/busy/);
    expect(optimizeBlocked({ process: { kind: "none" }, turn: { kind: "idle" } })).toMatch(/no running process/);
    expect(optimizeBlocked(undefined)).toMatch(/no running process/);
  });

  test("a busy session's button is off, and says why", async () => {
    liveAs("live", "working");
    const button = (await openPane()) as HTMLButtonElement;
    expect(button.disabled).toBe(true);
    expect(screen.getByText("This session is busy.")).toBeDefined();
    fireEvent.click(button);
    expect(sentText()).toBe("");
  });

  test("the Focus view's dialog, with no session beside it, has no button", async () => {
    act(() => useHive.setState({ claudeMdOpen: PROJECT }));
    render(<ClaudeMdDialog project={PROJECT} name="p" />);
    expect(await screen.findByRole("tablist", { name: "Which file" })).toBeDefined();
    expect(screen.queryByRole("button", { name: "Optimize" })).toBeNull();
  });
});

describe("what Optimize sends", () => {
  test("the default prompt and the file the pane shows", async () => {
    liveAs("live", "idle");
    const button = await openPane();
    fireEvent.click(button);
    await waitFor(() => expect(sentText()).toContain(DEFAULT_OPTIMIZE_PROMPT.slice(0, 40)));
    expect(sentText()).toContain("The file: the global CLAUDE.md.");
  });

  test("the user's own prompt in its place", async () => {
    act(() => useHive.setState({ settings: { ...fake.settingsState, optimizePrompt: "Make it shorter" } }));
    liveAs("live", "idle");
    fireEvent.click(await openPane());
    await waitFor(() => expect(sentText()).toContain("Make it shorter"));
    expect(sentText()).not.toContain(DEFAULT_OPTIMIZE_PROMPT.slice(0, 40));
  });
});

describe("which file it names", () => {
  test("the project's, when the pane shows it", async () => {
    const hive = useHive.getState();
    const folder = { chat: { folder: "", folders: [] }, ...hive.overview, tiles: [{ key: PROJECT, path: PROJECT }] };
    act(() => useHive.setState({ overview: folder as never }));
    liveAs("live", "idle");
    fireEvent.click(await openPane());
    await waitFor(() => expect(sentText()).toContain("The file: this project's CLAUDE.md."));
  });
});

describe("the prompt in Settings", () => {
  test("the shortcut opens the page with the box focused", async () => {
    liveAs("live", "idle");
    await openPane();
    fireEvent.click(screen.getByRole("button", { name: "Change what Optimize asks" }));
    expect(useHive.getState().settingsOpen).toBe(true);
    cleanup();
    useHive.setState({ settingsSection: "instructions" });
    render(<SettingsPage />);
    const box = screen.getByRole("textbox", { name: "What Optimize asks the session" });
    await waitFor(() => expect(document.activeElement).toBe(box));
    act(() => useHive.getState().setSettingsOpen(false));
    expect(useHive.getState().settingsAt).toBeNull();
  });

  test("is kept as the box is left, not as it is typed in", async () => {
    useHive.setState({ settingsSection: "instructions" });
    render(<SettingsPage />);
    const box = screen.getByRole("textbox", { name: "What Optimize asks the session" });
    fireEvent.change(box, { target: { value: "Make it shorter" } });
    expect(fake.calls.some((c) => c.startsWith("setOptimizePrompt"))).toBe(false);
    fireEvent.blur(box);
    await waitFor(() => expect(fake.calls).toContain('setOptimizePrompt "Make it shorter"'));
  });

  test("is kept when the page closes with the box still focused", async () => {
    useHive.setState({ settingsSection: "instructions" });
    const view = render(<SettingsPage />);
    fireEvent.change(screen.getByRole("textbox", { name: "What Optimize asks the session" }), { target: { value: "Closing" } });
    view.unmount();
    await waitFor(() => expect(fake.calls).toContain('setOptimizePrompt "Closing"'));
  });

  test("an emptied box goes back to the default", async () => {
    act(() => useHive.setState({ settings: { ...fake.settingsState, optimizePrompt: "Mine" } }));
    useHive.setState({ settingsSection: "instructions" });
    render(<SettingsPage />);
    const box = screen.getByRole("textbox", { name: "What Optimize asks the session" }) as HTMLTextAreaElement;
    expect(box.value).toBe("Mine");
    fireEvent.change(box, { target: { value: "   " } });
    fireEvent.blur(box);
    await waitFor(() => expect(fake.calls).toContain("setOptimizePrompt null"));
    expect(box.value).toBe(DEFAULT_OPTIMIZE_PROMPT);
  });
});

describe("the 7b.17 review's findings", () => {
  test("rv3: a page opened before the settings arrive never overwrites the saved prompt", async () => {
    act(() => useHive.setState({ settings: null }));
    useHive.setState({ settingsSection: "instructions" });
    const view = render(<SettingsPage />);
    act(() => useHive.setState({ settings: { ...fake.settingsState, optimizePrompt: "Mine" } }));
    const box = (await screen.findByRole("textbox", { name: "What Optimize asks the session" })) as HTMLTextAreaElement;
    expect(box.value).toBe("Mine");
    fireEvent.blur(box);
    view.unmount();
    await act(async () => {
      await Promise.resolve();
    });
    expect(fake.calls.some((c) => c.startsWith("setOptimizePrompt"))).toBe(false);
  });
});
