// Phase 7b.26 in the UI: local model servers (items 258 and 259, decided with the user
// 2026-11-11). Settings keeps the user's servers, their keys going to the Credential Manager and
// never coming back; a new session's model picker has Claude and Local sections, and a session on
// a server shows only that server.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { Composer, sessionServer } from "./chat/Composer";
import { HandoffDialog, handoffReply } from "./chat/Handoff";
import { HANDOFF_PROMPT, targetFor } from "./chat/live";
import { serverId } from "./chrome/LocalServers";
import { SettingsPage } from "./chrome/Settings";
import { spent } from "./chrome/spendLimits";
import { createFake, type Fake } from "./fake";
import type { Item, LocalServer, Target } from "./generated/core";
import { setIpc } from "./ipc";
import { previewCovered, useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

const QWEN: LocalServer = { id: "qwen", name: "Qwen on llama", url: "http://localhost:8080", model: "qwen3-coder", context: 262144, sessions: null };
const NEMO: LocalServer = { id: "nemo", name: "Nemotron", url: "http://localhost:8080", model: "nemotron", context: 65536, sessions: null };

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

function withServers(servers: LocalServer[], sessions: Record<string, string> = {}) {
  fake.settingsState = { ...fake.settingsState, localServers: servers, localSessions: sessions };
  act(() => useHive.setState({ settings: fake.settingsState }));
}

function openLocal() {
  useHive.setState({ settingsSection: "local" });
  render(<SettingsPage />);
}

const input = (name: string) => screen.getByLabelText<HTMLInputElement>(name);

describe("item 258: servers in Settings", () => {
  test("a server added is saved with its key, which the page never shows again", async () => {
    withServers([]);
    openLocal();
    fireEvent.click(screen.getByRole("button", { name: "Add a server" }));
    fireEvent.change(input("Name"), { target: { value: "Qwen on llama" } });
    fireEvent.change(input("Address"), { target: { value: "http://localhost:8080/" } });
    fireEvent.change(input("Model id"), { target: { value: "qwen3-coder" } });
    fireEvent.change(input("Context window, in tokens"), { target: { value: "262,144" } });
    fireEvent.change(input("Key"), { target: { value: "sk-local" } });
    expect(input("Key").type).toBe("password");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(fake.calls).toContain("saveLocalServer qwen-on-llama set"));
    expect(fake.localKeys["qwen-on-llama"]).toBe("sk-local");
    const list = await screen.findByRole("list", { name: "Local model servers" });
    await waitFor(() => expect(list.textContent).toContain("key saved"));
    expect(list.textContent).toContain("262,144 tokens");
    expect(document.body.textContent).not.toContain("sk-local");

    // Edited with the key left blank: the saved key is kept, and the field does not hold it.
    fireEvent.click(within(list).getByRole("button", { name: "Edit" }));
    expect(input("Key").value).toBe("");
    expect(input("Key").placeholder).toContain("saved");
    fireEvent.change(input("Name"), { target: { value: "Qwen" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(fake.calls).toContain("saveLocalServer qwen-on-llama keep"));
    expect(fake.localKeys["qwen-on-llama"]).toBe("sk-local");
  });

  test("the saved key can be removed, and a server removed keeps its sessions' records", async () => {
    withServers([QWEN], { s1: "qwen" });
    fake.localKeys.qwen = "k";
    openLocal();
    const list = screen.getByRole("list", { name: "Local model servers" });
    await waitFor(() => expect(list.textContent).toContain("key saved"));
    fireEvent.click(within(list).getByRole("button", { name: "Edit" }));
    fireEvent.click(screen.getByLabelText("Remove the saved key"));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(fake.calls).toContain("saveLocalServer qwen remove"));
    await waitFor(() => expect(screen.getByRole("list", { name: "Local model servers" }).textContent).toContain("no key"));
    fireEvent.click(within(screen.getByRole("list", { name: "Local model servers" })).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(useHive.getState().settings?.localServers).toEqual([]));
    expect(useHive.getState().settings?.localSessions).toEqual({ s1: "qwen" });
  });

  test("a server core refuses says why and stays open", async () => {
    withServers([]);
    fake.saveLocalServer = async () => {
      throw "llama.example is not an http or https address";
    };
    openLocal();
    fireEvent.click(screen.getByRole("button", { name: "Add a server" }));
    fireEvent.change(input("Name"), { target: { value: "Q" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect((await screen.findByRole("alert")).textContent).toContain("not an http or https address");
    expect(screen.getByRole("form", { name: "Add a server" })).toBeDefined();
  });

  test("Test shows the server's answer, or why there was none", async () => {
    withServers([QWEN, NEMO]);
    fake.localTests.nemo = new Error("API Error: Connection refused");
    openLocal();
    const [qwen, nemo] = within(screen.getByRole("list", { name: "Local model servers" })).getAllByRole("listitem");
    fireEvent.click(within(qwen!).getByRole("button", { name: "Test" }));
    fireEvent.click(within(nemo!).getByRole("button", { name: "Test" }));
    await waitFor(() => expect(within(qwen!).getByRole("status").textContent).toBe("Answered: ok"));
    await waitFor(() => expect(within(nemo!).getByRole("status").textContent).toContain("Connection refused"));
    expect(fake.calls).toContain("testLocalServer qwen");
  });

  test("a new server never takes the id of a removed one whose sessions are recorded", async () => {
    // Re-review RR3: those sessions would resume on a different server, model and key.
    withServers([], { s1: "qwen" });
    openLocal();
    fireEvent.click(screen.getByRole("button", { name: "Add a server" }));
    fireEvent.change(input("Name"), { target: { value: "Qwen" } });
    fireEvent.change(input("Address"), { target: { value: "http://localhost:8080" } });
    fireEvent.change(input("Model id"), { target: { value: "other-model" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(fake.calls).toContain("saveLocalServer qwen-2 keep"));
  });

  test("a server's id comes from its name and never repeats one kept", () => {
    expect(serverId("Qwen on llama!", [])).toBe("qwen-on-llama");
    expect(serverId("Qwen", ["qwen"])).toBe("qwen-2");
    expect(serverId("Qwen", ["qwen", "qwen-2"])).toBe("qwen-3");
    expect(serverId("***", [])).toBe("server");
    expect(serverId("a".repeat(60), []).length).toBeLessThanOrEqual(32);
  });
});

describe("item 259: the model picker's Local section", () => {
  const picker = () => screen.getByRole<HTMLSelectElement>("combobox", { name: "Model" });
  const groups = () => [...picker().querySelectorAll("optgroup")].map((g) => [g.label, ...[...g.querySelectorAll("option")].map((o) => o.textContent)]);

  test("a new session offers Claude and Local, and a server picked goes with its start", () => {
    withServers([QWEN]);
    act(() => useHive.getState().newSession("E:\\p", "E:\\p"));
    const session = Object.keys(useHive.getState().drafts)[0]!;
    render(<Composer session={session} />);
    expect(groups()).toEqual([["Claude"], ["Local", "Qwen on llama"]]);
    fireEvent.change(picker(), { target: { value: "local:qwen" } });
    expect(picker().value).toBe("local:qwen");
    const state = useHive.getState();
    expect(state.choices[session]).toMatchObject({ model: null, local: "qwen" });
    expect(targetFor(session, "E:\\p", state.drafts[session], state.choices[session]).local).toBe("qwen");
    // A fork or a resume never names one: core places it by its record.
    const fork = { project: "p", cwd: "E:\\p", start: { kind: "fork" as const, from: session } };
    expect(targetFor("f", "E:\\p", fork, state.choices[session]).local).toBeNull();
    // Back on Claude: the server choice goes.
    fireEvent.change(picker(), { target: { value: "" } });
    expect(useHive.getState().choices[session]?.local).toBeNull();
    expect(fake.calls.some((c) => c.startsWith("setModel"))).toBe(false);
  });

  test("a Claude model picked on a new session whose process runs on a server is not sent to it", async () => {
    withServers([QWEN]);
    const session = useHive.getState().newSession("E:/p", "E:/p");
    await fake.live.warm({ session, cwd: "E:/p", start: { kind: "new" }, model: null, effort: null, mode: null, resumeUnknown: false, local: "qwen" });
    act(() => useHive.setState({ live: { [session]: { ...fake.live.liveState(session)!, process: { kind: "live", pid: 7, sinceMs: 0 }, local: "qwen" } } }));
    act(() => useHive.getState().setModel(session, "opus"));
    // Review finding 4: the next start takes it, on the login; the server's process never hears it.
    expect(fake.calls.some((c) => c.startsWith("setModel"))).toBe(false);
    expect(useHive.getState().choices[session]).toMatchObject({ model: "opus", local: null });
  });

  test("a fork of a session on a server shows only that server", () => {
    withServers([QWEN, NEMO], { onqwen: "qwen" });
    act(() => useHive.setState({ drafts: { f1: { project: "E:/p", cwd: "E:/p", start: { kind: "fork", from: "onqwen" } } } }));
    render(<Composer session="f1" />);
    // Review finding 5: core places a fork on its parent's server, so the picker says so.
    expect([...screen.getByRole<HTMLSelectElement>("combobox", { name: "Model" }).options].map((o) => o.textContent)).toEqual(["Qwen on llama"]);
  });

  test("with no servers the picker is as it was", () => {
    withServers([]);
    act(() => useHive.getState().newSession("E:\\p", "E:\\p"));
    render(<Composer session={Object.keys(useHive.getState().drafts)[0]!} />);
    expect(groups()).toEqual([]);
  });

  test("a session on a server shows only that server, and a session on Claude no Local section", () => {
    withServers([QWEN, NEMO], { onqwen: "qwen" });
    render(<Composer session="onqwen" />);
    expect([...picker().options].map((o) => o.textContent)).toEqual(["Qwen on llama"]);
    cleanup();
    render(<Composer session="claude" />);
    expect(groups()).toEqual([]);
    expect([...picker().options].map((o) => o.textContent)).not.toContain("Nemotron");
  });

  test("a session's server is its pick, else Hive's record, else the one its model names", () => {
    const servers = [QWEN, NEMO];
    expect(sessionServer(servers, true, "nemo", "qwen", null)?.id).toBe("nemo");
    expect(sessionServer(servers, true, null, null, "qwen3-coder")).toBeNull();
    expect(sessionServer(servers, false, null, "qwen", "nemotron")?.id).toBe("qwen");
    expect(sessionServer(servers, false, null, null, "nemotron")?.id).toBe("nemo");
    expect(sessionServer(servers, false, null, "gone", "nemotron")).toBeNull();
    expect(sessionServer(servers, false, null, null, "claude-opus-5-5")).toBeNull();
  });
});

describe("item 261: local sessions are not counted in spend", () => {
  async function liveOn(session: string, local: string | null, spendUsd: number) {
    await fake.live.warm({ session, cwd: "E:/p", start: { kind: "new" }, model: null, effort: null, mode: null, resumeUnknown: false, local });
    return { ...fake.live.liveState(session)!, local, spendUsd, turns: 1 };
  }

  test("the spend limits add none of what a local session reports", async () => {
    const live = { a: await liveOn("a", null, 1), b: await liveOn("b", "qwen", 3) };
    const now = Date.now();
    expect(spent(null, live, now)).toEqual({ day: 1_000_000, week: 1_000_000, month: 1_000_000 });
  });

  test("a local session's message box shows its tokens and no dollars", async () => {
    withServers([QWEN], { b: "qwen" });
    const b = await liveOn("b", "qwen", 3);
    act(() => useHive.setState({ live: { b } }));
    const { container } = render(<Composer session="b" />);
    expect(container.querySelector(".composer-readout")?.textContent).not.toContain("$");
    cleanup();
    const a = await liveOn("a", null, 1.5);
    act(() => useHive.setState({ live: { a } }));
    const shown = render(<Composer session="a" />);
    expect(shown.container.querySelector(".composer-readout")?.textContent).toContain("$1.50");
  });
});

describe("item 262: continue on another model through a handoff", () => {
  const prompt = (uuid: string, text: string) => ({ id: `line:${uuid}`, pos: 0, time: null, abandoned: false, body: { kind: "prompt", text, attachments: [], queued: false } }) as unknown as Item;
  const reply = (id: string, ...texts: string[]) =>
    ({ id: `reply:${id}`, pos: 1, time: null, abandoned: false, body: { kind: "reply", model: null, apiError: null, blocks: texts.map((text) => ({ kind: "text", text })) } }) as unknown as Item;

  test("the handoff is the last reply with text after the prompt Hive sent", () => {
    const items = [reply("old", "before"), prompt("u", HANDOFF_PROMPT), reply("r1", "Reading the files."), reply("r2", "## Goal", "Ship 7b.26."), reply("r3")];
    expect(handoffReply(items, "u")).toBe("## Goal\n\nShip 7b.26.");
    expect(handoffReply(items.slice(0, 2), "u")).toBeNull();
    expect(handoffReply(items, "other")).toBeNull();
  });

  test("a started session's picker offers it, and picking it asks the session, changing no model", async () => {
    withServers([]);
    act(() => useHive.setState({ facts: { started: { model: "claude-opus-5-5" } } as never }));
    render(<Composer session="started" />);
    const picker = screen.getByRole<HTMLSelectElement>("combobox", { name: "Model" });
    expect([...picker.options].map((o) => o.textContent)).toContain("Continue on another model...");
    act(() => useHive.getState().newSession("E:/p", "E:/p"));
    const fresh = Object.keys(useHive.getState().drafts)[0]!;
    cleanup();
    render(<Composer session={fresh} />);
    expect([...screen.getByRole<HTMLSelectElement>("combobox", { name: "Model" }).options].map((o) => o.textContent)).not.toContain("Continue on another model...");
  });

  test("the reply opens to edit, and Start opens a new session on the model picked with it", async () => {
    withServers([QWEN]);
    const targets: Target[] = [];
    const send = fake.send.bind(fake);
    fake.send = async (target, message) => {
      targets.push(target);
      return send(target, message);
    };
    const from = useHive.getState().newSession("E:/p", "E:/p");
    render(<HandoffDialog />);
    await act(() => useHive.getState().askHandoff(from));
    const asked = useHive.getState().handoff!;
    expect(fake.calls).toContain(`send ${from} new ${HANDOFF_PROMPT}`);
    expect(screen.getByRole("status").textContent).toContain("writing its handoff");
    act(() =>
      useHive.setState({
        sessions: { ...useHive.getState().sessions, [from]: { items: [prompt(asked.uuid, HANDOFF_PROMPT), reply("r", "Goal: ship.")], more: false, complete: true, loading: false, waiting: false, error: null } },
      }),
    );
    const box = await screen.findByLabelText<HTMLTextAreaElement>("Handoff");
    expect(box.value).toBe("Goal: ship.");
    fireEvent.change(box, { target: { value: "Goal: ship, edited." } });
    fireEvent.change(screen.getByLabelText("Continue on"), { target: { value: "local:qwen" } });
    fireEvent.click(screen.getByRole("button", { name: "Start the new session" }));
    await waitFor(() => expect(useHive.getState().handoff).toBeNull());
    const started = targets.at(-1)!;
    expect(started.session).not.toBe(from);
    expect(started.start).toEqual({ kind: "new" });
    expect(started.cwd).toBe("E:/p");
    expect(started.local).toBe("qwen");
    expect(fake.calls).toContain(`send ${started.session} new Goal: ship, edited.`);
  });

  test("a turn that ends with no handoff says so, and one that comes late still opens", async () => {
    const from = useHive.getState().newSession("E:/p", "E:/p");
    render(<HandoffDialog />);
    await act(() => useHive.getState().askHandoff(from));
    const asked = useHive.getState().handoff!;
    const base = { ...fake.live.liveState(from)!, process: { kind: "live" as const, pid: 7, sinceMs: 0 }, turn: { kind: "idle" as const } };
    const items = (more: Item[]) => ({ [from]: { items: [prompt(asked.uuid, HANDOFF_PROMPT), ...more], more: false, complete: true, loading: false, waiting: false, error: null } });
    // Review finding 6: the turn ended (an API error, a Stop) and wrote no text.
    act(() => useHive.setState({ live: { [from]: { ...base, turns: base.turns + 1 } }, sessions: items([reply("r1")]) }));
    expect((await screen.findByRole("alert")).textContent).toContain("ended without a handoff");
    act(() => useHive.setState({ sessions: items([reply("r1"), reply("r2", "Late handoff.")]) }));
    expect((await screen.findByLabelText<HTMLTextAreaElement>("Handoff")).value).toBe("Late handoff.");
  });

  test("asked while a turn runs, that turn's end is not taken for the handoff's", async () => {
    const from = useHive.getState().newSession("E:/p", "E:/p");
    const base = { ...fake.live.liveState(from)!, agents: [], process: { kind: "live" as const, pid: 7, sinceMs: 0 } };
    act(() => useHive.setState({ live: { [from]: { ...base, turns: 3, turn: { kind: "working" as const, sinceMs: 0 } } } }));
    render(<HandoffDialog />);
    await act(() => useHive.getState().askHandoff(from));
    // Re-review RR4: the running turn ends; the request's own has not begun.
    act(() => useHive.setState({ live: { [from]: { ...base, turns: 4, turn: { kind: "idle" as const } } } }));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByRole("status").textContent).toContain("writing its handoff");
    act(() => useHive.setState({ live: { [from]: { ...base, turns: 5, turn: { kind: "idle" as const } } } }));
    expect((await screen.findByRole("alert")).textContent).toContain("ended without a handoff");
  });

  test("a refusal after the request was taken says why", async () => {
    const from = useHive.getState().newSession("E:/p", "E:/p");
    render(<HandoffDialog />);
    await act(() => useHive.getState().askHandoff(from));
    const live = { ...fake.live.liveState(from)!, process: { kind: "asleep" as const }, turn: { kind: "idle" as const }, refused: { kind: "elsewhere" as const }, notice: "This session is live in another window." };
    act(() => useHive.setState({ live: { [from]: live } }));
    expect((await screen.findByRole("alert")).textContent).toContain("live in another window");
  });

  test("a session that cannot be asked says why, and the dialog covers the preview", async () => {
    fake.send = async () => {
      throw "This session is live in another window, so Hive did not resume it.";
    };
    const from = useHive.getState().newSession("E:/p", "E:/p");
    render(<HandoffDialog />);
    await act(() => useHive.getState().askHandoff(from));
    expect((await screen.findByRole("alert")).textContent).toContain("another window");
    expect(previewCovered(useHive.getState())).toBe(true);
  });
});

describe("item 262 in the window", () => {
  test("Esc closes the handoff's dialog first", async () => {
    render(<App />);
    await findTile("atlas");
    const from = useHive.getState().newSession("E:/p", "E:/p");
    await act(() => useHive.getState().askHandoff(from));
    expect(screen.getByRole("dialog", { name: "Continue on another model" })).toBeDefined();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(useHive.getState().handoff).toBeNull();
    expect(screen.queryByRole("dialog", { name: "Continue on another model" })).toBeNull();
  });
});
