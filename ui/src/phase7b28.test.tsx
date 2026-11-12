// Phase 7b.28 in the UI: Codex sessions. A new one's thread starts on the click and its tab opens
// on the id Codex named (option 1, chosen 2026-11-12); a Codex session's target says so; its
// composer offers none of Claude's pickers; and its streaming reply lands on its own row.

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { draftSummary } from "./chat/ChatView";
import { Composer } from "./chat/Composer";
import { Tabs } from "./chat/Tabs";
import { HANDOFF_PROMPT, targetFor, unlanded } from "./chat/live";
import { CleanupDialog } from "./chrome/Cleanup";
import { SettingsPage } from "./chrome/Settings";
import { createFake, type Fake } from "./fake";
import { DEFAULT_HANDOFF_PROMPT, type Item, type Target } from "./generated/core";
import { setIpc } from "./ipc";
import { gitPaneOpen, useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
});

describe("7b.28: a new Codex session", () => {
  test("its thread starts on the click and its tab opens on the thread's id", async () => {
    let id: string | null = null;
    await act(async () => {
      id = await useHive.getState().newCodexSession("E:/p", "E:/p");
    });
    expect(fake.calls).toContain("startCodex E:/p");
    expect(id).toMatch(/^codex-thread-/);
    const state = useHive.getState();
    expect(state.view).toEqual({ kind: "session", project: "E:/p", session: id });
    expect(state.drafts[id!]).toEqual({ project: "E:/p", cwd: "E:/p", start: { kind: "resume" }, engine: "codex" });
  });

  test("a message to it names the Codex engine and resumes its thread", async () => {
    const sent: Target[] = [];
    const send = fake.send.bind(fake);
    fake.send = (target, message) => {
      sent.push(target);
      return send(target, message);
    };
    let id: string | null = null;
    await act(async () => {
      id = await useHive.getState().newCodexSession("E:/p", "E:/p");
    });
    await act(async () => {
      await useHive.getState().send(id!, "hello", []);
    });
    expect(sent).toHaveLength(1);
    expect(sent[0]).toMatchObject({ session: id, start: { kind: "resume" }, engine: "codex" });
  });

  test("a thread that could not start says why and opens no tab", async () => {
    fake.startCodex = () => Promise.reject("Hive could not start codex: not found");
    let id: string | null = "x";
    await act(async () => {
      id = await useHive.getState().newCodexSession("E:/p", "E:/p");
    });
    expect(id).toBeNull();
    expect(useHive.getState().error).toContain("could not start codex");
    expect(useHive.getState().drafts).toEqual({});
  });

  test("the tab strip's button starts one", async () => {
    render(<Tabs project="E:/p" sessions={[]} current="" root="E:/p" />);
    await act(async () => {
      screen.getByRole("button", { name: "New Codex session" }).click();
    });
    await vi.waitFor(() => expect(fake.calls).toContain("startCodex E:/p"));
  });
});

describe("7b.28: a Codex session's target and composer", () => {
  test("a Claude session's target names no engine; a Codex one's does", () => {
    const draft = { project: "E:/p", cwd: "E:/p", start: { kind: "resume" as const } };
    expect("engine" in targetFor("s", "E:/p", draft, undefined)).toBe(false);
    expect(targetFor("s", "E:/p", { ...draft, engine: "codex" }, undefined).engine).toBe("codex");
    expect(targetFor("s", "E:/p", undefined, undefined, false, null, "codex").engine).toBe("codex");
  });

  test("the composer offers no model, effort, mode or attachment, and says Codex", () => {
    act(() => useHive.setState({ drafts: { t1: { project: "E:/p", cwd: "E:/p", start: { kind: "resume" }, engine: "codex" } } }));
    render(<Composer session="t1" />);
    for (const name of ["Model", "Effort", "Permission mode"]) expect(screen.queryByRole("combobox", { name })).toBeNull();
    expect(screen.queryByRole("button", { name: "Attach" })).toBeNull();
    expect(screen.getByText("Codex")).toBeDefined();
  });

  test("a Claude session's composer keeps its pickers", () => {
    act(() => useHive.getState().newSession("E:/p", "E:/p"));
    const session = Object.keys(useHive.getState().drafts)[0]!;
    render(<Composer session={session} />);
    expect(screen.getByRole("combobox", { name: "Model" })).toBeDefined();
    expect(screen.queryByText("Codex")).toBeNull();
  });
});

describe("7b.28: a Codex reply streams onto its own row", () => {
  const reply = (id: string): Item => ({
    id,
    pos: 0,
    time: null,
    abandoned: false,
    body: { kind: "reply", model: null, blocks: [{ kind: "text", text: "ok" }], apiError: null },
  });

  test("the streamed text hides once the item with its id is read", () => {
    const overlay = { messageId: "codex:msg_1", blocks: [{ index: 0, kind: "text", text: "ok", tool: null }] };
    expect(unlanded(overlay, [])).toHaveLength(1);
    expect(unlanded(overlay, [reply("codex:msg_1")])).toHaveLength(0);
    expect(unlanded(overlay, [reply("codex:msg_2")])).toHaveLength(1);
  });
});

describe("7b.28 item 265: the git pane in the room beside the chat", () => {
  test("one pane at a time, per project: Git takes the preview's place in its own project only", () => {
    act(() => useHive.setState({ view: { kind: "session", project: "E:/a", session: "s1" } }));
    act(() => useHive.getState().setPreviewOpen(true));
    act(() => useHive.getState().setGitOpen(true));
    expect(useHive.getState().sidePane["E:/a"]).toBe("git");
    act(() => useHive.setState({ view: { kind: "session", project: "E:/b", session: "s2" } }));
    expect(gitPaneOpen(useHive.getState())).toBe(false);
    act(() => useHive.getState().setGitOpen(false));
    // Closing in another project leaves it.
    expect(useHive.getState().sidePane["E:/a"]).toBe("git");
    act(() => useHive.setState({ view: { kind: "session", project: "E:/a", session: "s1" } }));
    act(() => useHive.getState().setPreviewOpen(true));
    expect(gitPaneOpen(useHive.getState())).toBe(false);
    // Closing Git leaves another pane that shows.
    act(() => useHive.getState().setGitOpen(false));
    expect(useHive.getState().sidePane["E:/a"]).toBe("preview");
  });
});

describe("7b.28 item 266: the handoff prompt in Settings", () => {
  test("the Agent Instructions page holds it beside Optimize's, the default at first, kept as the box is left", async () => {
    act(() => useHive.setState({ settings: fake.settingsState, settingsSection: "instructions" }));
    render(<SettingsPage />);
    const box = screen.getByRole("textbox", { name: "What a handoff asks the session" }) as HTMLTextAreaElement;
    expect(box.value).toBe(DEFAULT_HANDOFF_PROMPT);
    expect(HANDOFF_PROMPT).toBe(DEFAULT_HANDOFF_PROMPT);
    expect(screen.getByRole("textbox", { name: "What Optimize asks the session" })).toBeDefined();
    fireEvent.change(box, { target: { value: "Just the next steps." } });
    expect(fake.calls.some((c) => c.startsWith("setHandoffPrompt"))).toBe(false);
    fireEvent.blur(box);
    await vi.waitFor(() => expect(fake.calls).toContain('setHandoffPrompt "Just the next steps."'));
    fireEvent.change(box, { target: { value: "  " } });
    fireEvent.blur(box);
    await vi.waitFor(() => expect(fake.calls).toContain("setHandoffPrompt null"));
    expect(box.value).toBe(DEFAULT_HANDOFF_PROMPT);
  });

  test("the Sessions page holds no prompt", () => {
    act(() => useHive.setState({ settings: fake.settingsState, settingsSection: "sessions" }));
    render(<SettingsPage />);
    expect(screen.queryByRole("textbox", { name: "What a handoff asks the session" })).toBeNull();
  });

  test("Continue on another model asks with the prompt Settings holds, or the default", async () => {
    act(() => useHive.setState({ settings: { ...fake.settingsState, handoffPrompt: "Just the next steps." } }));
    const from = useHive.getState().newSession("E:/p", "E:/p");
    await act(() => useHive.getState().askHandoff(from));
    expect(fake.calls).toContain(`send ${from} new Just the next steps.`);
    act(() => useHive.setState({ settings: { ...fake.settingsState, handoffPrompt: null }, handoff: null }));
    await act(() => useHive.getState().askHandoff(from));
    expect(fake.calls).toContain(`send ${from} new ${DEFAULT_HANDOFF_PROMPT}`);
  });
});

describe("7b.28 review: what Hive does not do to a Codex session", () => {
  const DAY = 86_400_000;
  const old = (id: string, engine?: "codex") => ({ id, title: id, lastPrompt: null, modifiedMs: Date.now() - 40 * DAY, live: "notLive" as const, ...(engine ? { engine } : {}) });

  // Finding 6: a Codex rollout is Codex's file (pillar 1), so Cleanup neither lists nor moves one.
  test("Clean up lists no Codex session, so its Move goes through", async () => {
    act(() => useHive.setState({ cleanup: { project: "E:/p", session: null } }));
    render(<CleanupDialog project="E:/p" sessions={[old("c1"), old("x1", "codex")]} />);
    const list = screen.getByRole("list", { name: "Sessions" });
    expect(list.textContent).toContain("c1");
    expect(list.textContent).not.toContain("x1");
    fireEvent.click(screen.getByRole("button", { name: "Move 1 to the Recycle Bin" }));
    await vi.waitFor(() => expect(fake.calls).toContain("deleteSessions E:/p c1"));
  });

  test("a Codex tab's menu offers no Recycle Bin move", () => {
    render(<Tabs project="E:/p" sessions={[old("x1", "codex")]} current="x1" root="E:/p" />);
    fireEvent.contextMenu(screen.getByRole("tab", { name: /x1/ }));
    expect(screen.queryByRole("menuitem", { name: /Recycle Bin/ })).toBeNull();
    expect(screen.getByRole("menuitem", { name: /Clean up sessions/ })).toBeDefined();
  });

  // Finding 5: a Codex session forks into nothing Hive can start, so Fork says so.
  test("Fork refuses a Codex session", () => {
    act(() => useHive.setState({ drafts: { x1: { project: "E:/p", cwd: "E:/p", start: { kind: "resume" }, engine: "codex" } } }));
    act(() => useHive.getState().fork("x1"));
    expect(useHive.getState().error).toContain("Codex");
    expect(Object.keys(useHive.getState().drafts)).toEqual(["x1"]);
  });
});

describe("7b.28 re-review D", () => {
  test("a Codex draft's tab says it is Codex's, so its menu offers no Recycle Bin move", () => {
    const summary = draftSummary("x1", { project: "E:/p", cwd: "E:/p", start: { kind: "resume" }, engine: "codex" }, Date.now());
    expect(summary.engine).toBe("codex");
    expect(draftSummary("c1", { project: "E:/p", cwd: "E:/p", start: { kind: "new" } }, Date.now()).engine).toBeUndefined();
  });
});
