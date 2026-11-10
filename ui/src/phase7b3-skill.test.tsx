// Phase 7b.3, a skill's side job opens (enhancement skill-side-job, decided 2026-10-24): a skill
// run in the session opens a sheet of the session's own rows from the call to the end of its
// turn, the skill's instructions collapsed above them; a skill run in a fork opens the fork's
// transcript, as a subagent's. The right panel's entry and the chat's Skill row both open it,
// and a turn still working is read on from its last row as the session grows.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { Item, SessionPage, SkillView, ToolCall } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

const at = (s: number) => new Date(Date.UTC(2026, 9, 24, 10, 0, s)).toISOString();

function reply(id: string, pos: number, text: string, tools: ToolCall[] = []): Item {
  return {
    id,
    pos,
    time: at(pos / 100),
    abandoned: false,
    body: { kind: "reply", model: "claude-opus-5-5", apiError: null, blocks: [{ kind: "text", text }, ...tools.map((t) => ({ ...t, kind: "tool" as const }))] },
  };
}

const preview = (text: string, offset: number, fullLen = text.length) => ({ text, fullLen, source: { offset, len: 64, block: 0 } });

function skillCall(id: string, name: string): ToolCall {
  return {
    id,
    name: "Skill",
    subject: name,
    agent: null,
    background: false,
    job: null,
    jobState: null,
    time: at(1),
    input: preview(`{"skill":"${name}"}`, 100),
    result: { text: preview(`Launching skill: ${name}`, 200), isError: false, images: [], time: at(2), detail: null, launched: false, task: null },
    reports: [],
  };
}

/** A shell call whose output was cut, at `offset`. */
function shell(id: string, offset: number): ToolCall {
  return {
    ...skillCall(id, "ls"),
    name: "Bash",
    input: preview('{"command":"ls"}', offset - 100),
    result: { text: preview("a.rs", offset, 5000), isError: false, images: [], time: at(3), detail: null, launched: false, task: null },
  };
}

const INSTRUCTIONS = preview("Base directory for this skill: /skills/doc-reconcile\n\nRead every page of the wiki.", 777, 5000);

function turn(items: Item[], ended: boolean): SkillView {
  return { kind: "turn", instructions: INSTRUCTIONS, items, ended };
}

/** Opens cinder's newest session, whose right panel lists the skill doc-reconcile, still running. */
async function cinder(view: (from: number | null) => SkillView) {
  fake = createFake({ now: Date.now() });
  fake.openSkill = async (session, job, from) => {
    fake.calls.push(`openSkill ${session} ${job} ${from ?? "all"}`);
    return structuredClone(view(from));
  };
  setIpc(fake);
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
}

const reads = () => fake.calls.filter((c) => c.startsWith("openSkill"));

describe("a skill run in the session", () => {
  test("opens from the right panel as its turn's rows, its instructions collapsed above them", async () => {
    await cinder(() => turn([reply("reply:k1", 100, "Loading the skill."), reply("reply:k2", 200, "Reading every page.", [shell("t1", 888)])], true));
    fireEvent.click(await screen.findByRole("button", { name: /^doc-reconcile: see what it is doing$/ }));
    const sheet = await screen.findByRole("region", { name: "skill doc-reconcile" });
    expect(await within(sheet).findByText("Reading every page.")).toBeDefined();
    expect(within(sheet).getByText("Loading the skill.")).toBeDefined();
    expect(reads()).toEqual(["openSkill cinder-s0 cinder-s0-j1 all"]);
    // The instructions are there, collapsed.
    const instructions = within(sheet).getByRole("button", { name: /^Instructions/ });
    expect(instructions.getAttribute("aria-expanded")).toBe("false");
    expect(within(sheet).queryByText("Read every page of the wiki.")).toBeNull();
    fireEvent.click(instructions);
    expect(within(sheet).getByText("Read every page of the wiki.")).toBeDefined();
    // Read whole from the session's own transcript, not from the sheet's view of it.
    fireEvent.click(within(sheet).getByRole("button", { name: "Show all of them" }));
    await waitFor(() => expect(fake.calls).toContain("payload cinder-s0 777"));
    // So do the turn's rows.
    fireEvent.click(within(sheet).getByRole("button", { name: /^Bash ls/ }));
    fireEvent.click(within(sheet).getByRole("button", { name: "Show all output" }));
    await waitFor(() => expect(fake.calls).toContain("payload cinder-s0 888"));
  });

  test("a growth while a read is on its way is read after it", async () => {
    let release = () => {};
    const held = new Promise<void>((resolve) => (release = resolve));
    const rows = [reply("reply:k1", 100, "Loading the skill.")];
    await cinder((from) => turn(from === null ? rows : [...rows, reply("reply:k2", 200, "Reading page one.")], false));
    const quick = fake.openSkill;
    // The first read waits until released.
    fake.openSkill = async (session, job, from) => {
      if (from === null) await held;
      return quick(session, job, from);
    };
    fireEvent.click(await screen.findByRole("button", { name: /^doc-reconcile: see what it is doing$/ }));
    const sheet = await screen.findByRole("region", { name: "skill doc-reconcile" });
    act(() => {
      const state = useHive.getState().sessions["cinder-s0"]!;
      useHive.setState({ sessions: { ...useHive.getState().sessions, "cinder-s0": { ...state, items: [...state.items] } } });
    });
    await act(async () => release());
    expect(await within(sheet).findByText("Reading page one.")).toBeDefined();
    expect(reads()).toEqual(["openSkill cinder-s0 cinder-s0-j1 all", "openSkill cinder-s0 cinder-s0-j1 100"]);
  });

  test("still working, it is read on from its last row as the session grows, then whole once it ends", async () => {
    const first = [reply("reply:k1", 100, "Loading the skill."), reply("reply:k2", 200, "Reading page one.")];
    const later = [reply("reply:k2", 200, "Reading page one."), reply("reply:k3", 300, "Reading page two.")];
    let ended = false;
    await cinder((from) => {
      if (from === null) return turn(ended ? [...first, later[1]!] : first, ended);
      if (from === 200) return turn(later, false);
      ended = true;
      return turn([later[1]!], true);
    });
    fireEvent.click(await screen.findByRole("button", { name: /^doc-reconcile: see what it is doing$/ }));
    const sheet = await screen.findByRole("region", { name: "skill doc-reconcile" });
    await within(sheet).findByText("Reading page one.");
    const grow = () =>
      act(() => {
        const state = useHive.getState().sessions["cinder-s0"]!;
        useHive.setState({ sessions: { ...useHive.getState().sessions, "cinder-s0": { ...state, items: [...state.items] } } });
      });
    grow();
    expect(await within(sheet).findByText("Reading page two.")).toBeDefined();
    // The row read again replaces the one read before.
    expect(within(sheet).getAllByText("Reading page one.")).toHaveLength(1);
    expect(reads()).toEqual(["openSkill cinder-s0 cinder-s0-j1 all", "openSkill cinder-s0 cinder-s0-j1 200"]);
    // The read that finds its end is followed by one whole read; after that, growth reads nothing.
    grow();
    await waitFor(() => expect(reads()).toHaveLength(4));
    expect(reads().slice(2)).toEqual(["openSkill cinder-s0 cinder-s0-j1 300", "openSkill cinder-s0 cinder-s0-j1 all"]);
    expect(within(sheet).getByText("Loading the skill.")).toBeDefined();
    grow();
    await new Promise((r) => setTimeout(r, 50));
    expect(reads()).toHaveLength(4);
  });
});

describe("a skill run in a fork", () => {
  test("opens the fork's transcript, as a subagent's, with no instructions above it", async () => {
    const page: SessionPage = {
      session: "agent:ag9",
      items: [
        { id: "line:f1", pos: 0, time: at(0), abandoned: false, body: { kind: "prompt", text: "Review the change.", attachments: [], queued: false, source: null } },
        reply("reply:f2", 100, "Nothing found."),
      ],
      more: false,
      complete: true,
    };
    await cinder(() => ({ kind: "forked", page }));
    fireEvent.click(await screen.findByRole("button", { name: /^doc-reconcile: see what it is doing$/ }));
    const sheet = await screen.findByRole("region", { name: "skill doc-reconcile" });
    expect(await within(sheet).findByText("Review the change.")).toBeDefined();
    expect(within(sheet).getByText("Nothing found.")).toBeDefined();
    expect(within(sheet).queryByRole("button", { name: /^Instructions/ })).toBeNull();
  });

  // Item 254 (the user's report, 2026-11-10): a forked skill's tab showed its fork as it stood when
  // it opened, until closed and opened again, where an Agent call's follows its transcript.
  test("a fork still running is followed, as a subagent's transcript is", async () => {
    const page: SessionPage = { session: "agent:ag9", items: [], more: false, complete: true };
    await cinder(() => ({ kind: "forked", page }));
    fireEvent.click(await screen.findByRole("button", { name: /^doc-reconcile: see what it is doing$/ }));
    await screen.findByRole("region", { name: "skill doc-reconcile" });
    await waitFor(() => expect(fake.calls).toContain("followSession agent:ag9"), { timeout: 3000 });
  });
});

describe("the chat's Skill row", () => {
  test("opens the skill's sheet too", async () => {
    fake = createFake({ now: Date.now() });
    const items: Item[] = [reply("reply:x", 0, "Loading it.", [skillCall("s1", "doc-reconcile")]), reply("reply:y", 300, "Reconciled.")];
    const open = fake.openSession.bind(fake);
    fake.openSession = async (s) => {
      await open(s);
      return { session: "atlas-s0", items, more: false, complete: true };
    };
    setIpc(fake);
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    const conversation = await screen.findByRole("region", { name: "Conversation" });
    fireEvent.click(within(conversation).getByRole("button", { name: "See what doc-reconcile did" }));
    const sheet = await screen.findByRole("region", { name: "skill doc-reconcile" });
    await waitFor(() => expect(fake.calls).toContain("openSkill atlas-s0 s1 all"));
    expect(within(sheet).getByRole("button", { name: /^Instructions/ })).toBeDefined();
  });

  test("its Open says what it does (item 68; the row's one Open since item 185)", async () => {
    fake = createFake({ now: Date.now() });
    const items: Item[] = [reply("reply:x", 0, "Loading it.", [skillCall("s1", "doc-reconcile")])];
    const open = fake.openSession.bind(fake);
    fake.openSession = async (s) => {
      await open(s);
      return { session: "atlas-s0", items, more: false, complete: true };
    };
    setIpc(fake);
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    const conversation = await screen.findByRole("region", { name: "Conversation" });
    fireEvent.pointerEnter(within(conversation).getByRole("button", { name: "See what doc-reconcile did" }));
    expect((await screen.findByRole("tooltip")).textContent).toBe("See what this skill did");
  });
});
