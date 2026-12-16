// Phase 7b.29 in the UI: Codex is as seamless as Claude Code or a local server. A new session is
// the one "+", and its model picker lists Codex's models beside Claude's; picking one makes the
// draft Codex's, whose first message starts its thread, the tab then taking the id Codex named.
// A Codex session's pickers are Codex's: its models, their efforts and the three presets, Full
// access asked about first, and Default said to run read-only while Codex's sandbox is not set up.

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { Composer, forgetComposers } from "./chat/Composer";
import { CODEX_MODES, codexChoice, targetFor } from "./chat/live";
import { createFake, type Fake, SAMPLE_CODEX } from "./fake";
import type { SessionFacts, Target } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  forgetComposers();
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
});

/** A new session's draft in project E:/p; its id. */
function newDraft(): string {
  let id = "";
  act(() => {
    id = useHive.getState().newSession("E:/p", "E:/p");
  });
  return id;
}

function options(name: string): (string | null)[] {
  return [...screen.getByRole("combobox", { name }).querySelectorAll("option")].map((o) => o.textContent);
}

function groups(): (string | null)[] {
  return [...screen.getByRole("combobox", { name: "Model" }).querySelectorAll("optgroup")].map((g) => g.getAttribute("label"));
}

/** The box takes the focus, as the user's click does: the draft warms and Codex's models are read. */
async function focusBox() {
  await act(async () => {
    fireEvent.focus(screen.getByRole("textbox", { name: "Message" }));
  });
  await vi.waitFor(() => expect(useHive.getState().codexModels).not.toBeNull());
}

describe("7b.29: Codex's models in the new session's picker", () => {
  test("read when the box takes the focus, once a run, and listed beside Claude's", async () => {
    const id = newDraft();
    render(<Composer session={id} />);
    expect(fake.calls).not.toContain("codexModels");
    await focusBox();
    expect(groups()).toEqual(["Claude", "Codex"]);
    expect(options("Model")).toEqual(expect.arrayContaining(["GPT-6-Luna (default)", "GPT-5.6-Terra", "GPT-5.6-Luna"]));
    await focusBox();
    expect(fake.calls.filter((c) => c === "codexModels")).toHaveLength(1);
  });

  test("never only because a view showed: a draft that is not focused reads nothing", () => {
    const id = newDraft();
    render(<Composer session={id} />);
    expect(fake.calls).not.toContain("codexModels");
  });

  test("a Codex that cannot list them leaves the Codex group out and is asked again later", async () => {
    fake.codex = { failed: "Codex is not installed (no codex on PATH)." };
    const id = newDraft();
    render(<Composer session={id} />);
    await focusBox();
    expect(screen.getByRole("combobox", { name: "Model" }).querySelector("optgroup[label=Codex]")).toBeNull();
    fake.codex = SAMPLE_CODEX;
    await act(async () => {
      fireEvent.focus(screen.getByRole("combobox", { name: "Model" }));
    });
    await vi.waitFor(() => expect(groups()).toContain("Codex"));
  });
});

describe("7b.29: a Codex model makes the draft Codex's", () => {
  test("its pickers become Codex's, and a Claude model turns it back", async () => {
    const id = newDraft();
    render(<Composer session={id} />);
    await focusBox();
    act(() => useHive.getState().setMode(id, "plan"));
    act(() => useHive.getState().setModel(id, codexChoice("gpt-5.6-terra")));
    expect(useHive.getState().drafts[id]?.engine).toBe("codex");
    expect(useHive.getState().choices[id]).toMatchObject({ model: "gpt-5.6-terra", mode: null });
    // The sandboxed preset shares the Default's sandbox, so it runs read-only too (2026-12-15).
    expect(options("Permission mode")).toEqual(["Read only", "Default (read-only here)", "Sandboxed, no asking (read-only here)", "Full access"]);
    expect(options("Effort")).toContain("Ultra effort");
    expect(screen.queryByRole("button", { name: "Attach" })).toBeNull();
    // The draft can still go back to Claude, from the same picker.
    expect(groups()).toEqual(["Claude", "Codex"]);
    act(() => useHive.getState().setModel(id, ""));
    expect(useHive.getState().drafts[id]?.engine).toBeUndefined();
    expect(options("Permission mode")).not.toContain("Full access");
  });

  test("its first message starts the thread, and the tab takes the thread's id with its message", async () => {
    const sent: Target[] = [];
    const send = fake.send.bind(fake);
    fake.send = (target, message) => {
      sent.push(target);
      return send(target, message);
    };
    const id = newDraft();
    // Listening, as the app does from its start: the rename comes as the shell's event.
    await act(async () => {
      useHive.getState().start();
      await new Promise((r) => setTimeout(r, 0));
    });
    act(() => {
      useHive.getState().setModel(id, codexChoice("gpt-5.6-luna"));
      useHive.getState().setEffort(id, "low");
      useHive.getState().setMode(id, "read-only");
    });
    await act(async () => {
      await useHive.getState().send(id, "hello", []);
    });
    expect(sent[0]).toMatchObject({ session: id, start: { kind: "new" }, engine: "codex", model: "gpt-5.6-luna", effort: "low", mode: "read-only" });
    const s = useHive.getState();
    expect(s.view).toEqual({ kind: "session", project: "E:/p", session: "codex-thread-1" });
    expect(s.drafts[id]).toBeUndefined();
    expect(s.drafts["codex-thread-1"]).toEqual({ project: "E:/p", cwd: "E:/p", start: { kind: "resume" }, engine: "codex" });
    expect(s.choices["codex-thread-1"]).toMatchObject({ model: "gpt-5.6-luna", effort: "low", mode: "read-only" });
    expect(s.live["codex-thread-1"]?.sent.map((m) => m.text)).toEqual(["hello"]);
    expect(s.live[id]).toBeUndefined();
    expect(s.sessions["codex-thread-1"]).toBeDefined();
  });

  test("what the box holds follows the rename", () => {
    const id = newDraft();
    const { unmount } = render(<Composer session={id} />);
    fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "half typed" } });
    unmount();
    act(() => useHive.getState().renamed(id, "codex-thread-9"));
    render(<Composer session="codex-thread-9" />);
    expect((screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement).value).toBe("half typed");
  });
});

describe("7b.29: a Codex session's pickers", () => {
  function codexSession(facts: Partial<SessionFacts> = {}) {
    act(() =>
      useHive.setState({
        drafts: { t1: { project: "E:/p", cwd: "E:/p", start: { kind: "resume" }, engine: "codex" } },
        facts: { t1: { model: "gpt-5.6-luna", context: null, branch: null, mode: null, files: [], jobs: [], lastReply: null, calls: [], codeMode: false, ...facts } },
        codexModels: SAMPLE_CODEX,
      }),
    );
    render(<Composer session="t1" />);
  }

  // Since 7b.31 a Codex session hands off too (it had no handoff in 7b.29).
  test("list Codex's models only, then the handoff, and the model it last ran on", () => {
    codexSession();
    expect(groups()).toEqual([]);
    expect(options("Model")).toEqual(["GPT-6-Luna (default)", "GPT-5.6-Terra", "GPT-5.6-Luna", "Continue on another model..."]);
    expect((screen.getByRole("combobox", { name: "Model" }) as HTMLSelectElement).value).toBe(codexChoice("gpt-5.6-luna"));
  });

  test("show the preset its rollout recorded, which a resume starts in", () => {
    codexSession({ mode: "full-access" });
    expect((screen.getByRole("combobox", { name: "Permission mode" }) as HTMLSelectElement).value).toBe("full-access");
  });

  test("Full access is asked about before it is taken", async () => {
    codexSession();
    fireEvent.change(screen.getByRole("combobox", { name: "Permission mode" }), { target: { value: "full-access" } });
    expect(useHive.getState().choices.t1?.mode).toBeUndefined();
    expect(screen.getByRole("alert").textContent).toContain("never asks first");
    fireEvent.click(screen.getByRole("button", { name: /^Keep/ }));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(useHive.getState().choices.t1?.mode).toBeUndefined();
    fireEvent.change(screen.getByRole("combobox", { name: "Permission mode" }), { target: { value: "full-access" } });
    fireEvent.click(screen.getByRole("button", { name: "Use Full access" }));
    expect(useHive.getState().choices.t1?.mode).toBe("full-access");
    // Another preset needs no word.
    fireEvent.change(screen.getByRole("combobox", { name: "Permission mode" }), { target: { value: "read-only" } });
    expect(useHive.getState().choices.t1?.mode).toBe("read-only");
    expect(screen.queryByRole("alert")).toBeNull();
  });

  test("Default says nothing more once Codex's sandbox is set up", () => {
    codexSession();
    act(() => useHive.setState({ codexModels: { ...SAMPLE_CODEX, sandboxReady: true } }));
    expect(options("Permission mode")).toEqual(CODEX_MODES.map((m) => m.label));
  });

  test("a running one hears a preset and a Codex model, never a Claude mode", async () => {
    codexSession();
    await act(async () => {
      await fake.warm(targetFor("t1", "E:/p", useHive.getState().drafts.t1, undefined));
    });
    act(() => useHive.getState().start());
    await vi.waitFor(() => expect(useHive.getState().live.t1?.process.kind).toBe("live"));
    act(() => {
      useHive.getState().setMode("t1", "plan");
      useHive.getState().setMode("t1", "read-only");
      useHive.getState().setModel("t1", codexChoice("gpt-5.6-terra"));
    });
    await vi.waitFor(() => expect(fake.calls).toContain("setModel t1 gpt-5.6-terra"));
    expect(fake.calls).toContain("setMode t1 read-only");
    expect(fake.calls).not.toContain("setMode t1 plan");
  });
});

describe("7b.29: a Codex session's resume", () => {
  test("starts on the preset and model its rollout recorded, unless others are picked", () => {
    const draft = { project: "E:/p", cwd: "E:/p", start: { kind: "resume" as const }, engine: "codex" as const };
    const target = targetFor("t1", "E:/p", draft, undefined, false, "read-only", "codex", "gpt-5.6-luna");
    expect(target).toMatchObject({ mode: "read-only", model: "gpt-5.6-luna", engine: "codex" });
    const picked = targetFor("t1", "E:/p", draft, { model: "gpt-6-luna", effort: null, mode: "full-access" }, false, "read-only", "codex", "gpt-5.6-luna");
    expect(picked).toMatchObject({ mode: "full-access", model: "gpt-6-luna" });
    // A Claude mode is no preset, and a Claude session's model is never passed on a resume.
    expect(targetFor("t1", "E:/p", draft, undefined, false, "plan", "codex").mode).toBeNull();
    expect(targetFor("c1", "E:/p", undefined, undefined, false, "plan", null, "claude-opus-5-5")).toMatchObject({ mode: "plan", model: null });
  });
});
