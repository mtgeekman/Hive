// Phase 7b.31: handoff to and from Codex (carried from 7b.29, agreed 2026-11-12), and a Codex
// model as Settings' default. "Continue on another model" lists Codex's models and starts a Codex
// session with the handoff; a Codex session hands off too; a Codex default makes a new draft
// Codex's.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { HandoffDialog, handoffReply } from "./chat/Handoff";
import { codexChoice, HANDOFF_PROMPT } from "./chat/live";
import { SettingsPage } from "./chrome/Settings";
import { createFake, type Fake, SAMPLE_CODEX } from "./fake";
import type { Item, Target } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

const prompt = (id: string, text: string) => ({ id, pos: 0, time: null, abandoned: false, body: { kind: "prompt", text, attachments: [], queued: false } }) as unknown as Item;
const reply = (id: string, ...texts: string[]) =>
  ({ id, pos: 1, time: null, abandoned: false, body: { kind: "reply", model: null, apiError: null, blocks: texts.map((text) => ({ kind: "text", text })) } }) as unknown as Item;

describe("a Codex session's handoff", () => {
  test("is found by the text Hive sent, its prompt row being Codex's item", () => {
    const items = [
      prompt("codex:msg_old", HANDOFF_PROMPT),
      reply("codex:msg_a", "An older handoff."),
      prompt("codex:msg_1", "Something else."),
      prompt("codex:msg_2", `${HANDOFF_PROMPT}\n`),
      reply("codex:msg_3", "## Goal", "Ship 7b.31."),
    ];
    expect(handoffReply(items, "hive-uuid", HANDOFF_PROMPT)).toBe("## Goal\n\nShip 7b.31.");
    // Not by the text in a Claude session, whose row keeps Hive's id.
    expect(handoffReply([prompt("line:x", HANDOFF_PROMPT), reply("reply:r", "No.")], "hive-uuid", HANDOFF_PROMPT)).toBeNull();
    expect(handoffReply(items.slice(0, 3), "hive-uuid", "Not what was asked.")).toBeNull();
  });
});

describe("continue on a Codex model", () => {
  test("the dialog lists Codex's models, and Start opens a Codex session with the handoff", async () => {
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
    expect(asked.asked).toBe(HANDOFF_PROMPT);
    act(() =>
      useHive.setState({
        sessions: { ...useHive.getState().sessions, [from]: { items: [prompt(`line:${asked.uuid}`, HANDOFF_PROMPT), reply("reply:r", "Goal: ship.")], more: false, complete: true, loading: false, waiting: false, error: null } },
      }),
    );
    await screen.findByLabelText("Handoff");
    const picker = screen.getByLabelText<HTMLSelectElement>("Continue on");
    await waitFor(() => expect(picker.querySelector("optgroup[label=Codex]")).not.toBeNull());
    const codex = [...picker.querySelectorAll("optgroup[label=Codex] option")].map((o) => o.textContent);
    expect(codex).toEqual(SAMPLE_CODEX.models.map((m) => m.label));
    fireEvent.change(picker, { target: { value: codexChoice("gpt-5.6-luna") } });
    fireEvent.click(screen.getByRole("button", { name: "Start the new session" }));
    await waitFor(() => expect(useHive.getState().handoff).toBeNull());
    const started = targets.at(-1)!;
    expect(started.session).not.toBe(from);
    expect(started.engine).toBe("codex");
    expect(started.model).toBe("gpt-5.6-luna");
    expect(fake.calls).toContain(`send ${started.session} new Goal: ship.`);
  });

  test("with Codex not listing its models the dialog leaves its group out", async () => {
    fake.codex = { failed: "Codex keeps no data folder on this machine." };
    const from = useHive.getState().newSession("E:/p", "E:/p");
    render(<HandoffDialog />);
    await act(() => useHive.getState().askHandoff(from));
    const asked = useHive.getState().handoff!;
    act(() =>
      useHive.setState({
        sessions: { ...useHive.getState().sessions, [from]: { items: [prompt(`line:${asked.uuid}`, HANDOFF_PROMPT), reply("reply:r", "Goal.")], more: false, complete: true, loading: false, waiting: false, error: null } },
      }),
    );
    await screen.findByLabelText("Handoff");
    await waitFor(() => expect(useHive.getState().codexModels).not.toBeNull());
    expect(screen.getByLabelText<HTMLSelectElement>("Continue on").querySelector("optgroup[label=Codex]")).toBeNull();
  });
});

describe("a Codex model as Settings' default", () => {
  test("is offered in Settings and saved as the pickers name it", async () => {
    act(() => useHive.setState({ settings: fake.settingsState, settingsSection: "sessions" as never }));
    render(<SettingsPage />);
    const model = await waitFor(() => {
      const found = [...document.querySelectorAll("select")].find((s) => s.querySelector("optgroup[label=Codex]"));
      expect(found).toBeDefined();
      return found!;
    });
    fireEvent.change(model, { target: { value: codexChoice("gpt-5.6-terra") } });
    await waitFor(() => expect(useHive.getState().settings?.defaultModel).toBe(codexChoice("gpt-5.6-terra")));
  });

  test("makes a new draft Codex's, on its model, Codex's default preset and the effort kept", () => {
    act(() => useHive.setState({ settings: { ...fake.settingsState, defaultModel: codexChoice("gpt-5.6-terra"), defaultEffort: "ultra", defaultMode: "plan" } }));
    let id = "";
    act(() => {
      id = useHive.getState().newSession("E:/p", "E:/p");
    });
    expect(useHive.getState().drafts[id]?.engine).toBe("codex");
    expect(useHive.getState().choices[id]).toMatchObject({ model: "gpt-5.6-terra", effort: "ultra", mode: null });
  });

  test("a Claude default leaves the draft Claude's, as before", () => {
    act(() => useHive.setState({ settings: { ...fake.settingsState, defaultModel: "opus", defaultMode: "plan" } }));
    let id = "";
    act(() => {
      id = useHive.getState().newSession("E:/p", "E:/p");
    });
    expect(useHive.getState().drafts[id]?.engine).toBeUndefined();
    expect(useHive.getState().choices[id]).toMatchObject({ model: "opus", mode: "plan" });
  });
});
