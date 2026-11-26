// Phase 7b.36: the header's Active agents button carries how many of the session's agents run now
// (the user's request of 2026-11-24, counting the session in view, running or waiting on the user:
// the user's choice of 2026-11-25), and shows no number when none does.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { runningAgents } from "./chat/ActiveAgents";
import { HeaderMore } from "./chat/HeaderMore";
import { CommandsButton } from "./chrome/Commands";
import { forgetAgentsAway } from "./chrome/Agents";
import { forgetAway } from "./chrome/ClaudeMd";
import { forgetSkillsAway } from "./chrome/Skills";
import { createFake, type Fake, projectNotes } from "./fake";
import type { AgentRun, Proposed, SideJob } from "./generated/core";
import { setIpc } from "./ipc";
import { previewIsOpen, useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const SESSION = "cinder-s0";

const job = (id: string, kind: string, state: string, forked?: boolean): SideJob =>
  ({ id, kind, name: id, detail: null, state, started: "2026-11-25T10:00:00.000Z", ended: state === "started" ? null : "2026-11-25T10:05:00.000Z", task: null, forked }) as SideJob;

// An ended run carries its end, as core records it since 7b.37.
const run = (session: string, state: AgentRun["state"]): AgentRun => ({ session, model: "qwen", mode: "readOnly", task: "t", startedMs: Date.now(), state, endedMs: state === "running" || state === "waiting" ? null : Date.now() });

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  // An editor's unsaved text outlives its pane, by design: no test's draft reaches the next.
  forgetAway();
  forgetSkillsAway();
  forgetAgentsAway();
});

describe("runningAgents", () => {
  const jobs = [
    job("sub-running", "agent", "started"),
    job("sub-done", "agent", "done"),
    job("shell", "shell", "started"),
    job("skill-inline", "skill", "started", false),
    job("skill-maybe-forked", "skill", "started"),
  ];
  const runs = [run("r1", "running"), run("r2", "waiting"), run("r3", "done"), run("r4", "failed")];
  const state = (process: string) =>
    ({
      facts: { [SESSION]: { jobs } },
      live: { [SESSION]: { jobs: [], agents: runs, process: { kind: process } } },
      overview: null,
    }) as never;

  test("counts running subagents, forked skills and the agents of Hive's tools running or waiting", () => {
    // sub-running, skill-maybe-forked, r1, r2; not the ended ones, the shell or the inline skill.
    expect(runningAgents(state("live"), SESSION)).toBe(4);
  });

  test("a subagent whose process is gone is stopped, not running", () => {
    // A skill has no end of its own (`sideJobs`), so the pane's tab and the count keep it.
    expect(runningAgents(state("exited"), SESSION)).toBe(3);
  });

  test("a session with nothing read counts none", () => {
    expect(runningAgents({ facts: {}, live: {}, overview: null } as never, SESSION)).toBe(0);
  });
});

describe("the header's button", () => {
  async function chat() {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    await act(() => fake.live.warm({ session: SESSION, cwd: "E:/dev/cinder", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
  }
  const button = () => screen.getByRole("button", { name: /^Active agents/ });

  test("shows how many run, and no number once they end", async () => {
    await chat();
    // The demo session's history holds a subagent that runs still.
    const base = runningAgents(useHive.getState(), SESSION);
    expect(within(button()).getByLabelText(`${base} running`)).toBeTruthy();
    act(() => fake.live.emitState({ ...fake.live.liveState(SESSION)!, agents: [run("cinder-s1", "running"), run("cinder-s2", "waiting")], revision: 5000 }));
    expect(within(button()).getByLabelText(`${base + 2} running`).textContent?.trim()).toBe(String(base + 2));
    act(() => fake.live.emitState({ ...fake.live.liveState(SESSION)!, agents: [run("cinder-s1", "done"), run("cinder-s2", "stopped")], revision: 5001 }));
    expect(within(button()).getByLabelText(`${base} running`)).toBeTruthy();
  });

  test("no number when none runs", async () => {
    await chat();
    // The history's running subagent taken away, and no agent of Hive's tools.
    act(() => useHive.setState((s) => ({ facts: { ...s.facts, [SESSION]: { ...s.facts[SESSION]!, jobs: [] } } })));
    act(() => fake.live.emitState({ ...fake.live.liveState(SESSION)!, jobs: [], agents: [], revision: 5000 }));
    expect(runningAgents(useHive.getState(), SESSION)).toBe(0);
    expect(within(button()).queryByLabelText(/running$/)).toBeNull();
    expect(button().textContent).toBe("Active agents");
  });
});

// Agent Instructions is one of the side panes (the user's request of 2026-11-24, the choices of
// 2026-11-25): its button and the others' take turns, an editor's unsaved text waits while another
// pane shows, Esc leaves it be, and it takes the others' width.
describe("Agent Instructions among the side panes", () => {
  async function chat() {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
  }
  const pressed = (name: RegExp) => screen.getByRole("button", { name }).getAttribute("aria-pressed");
  const room = () => screen.queryByRole("region", { name: /^CLAUDE\.md for / });

  test("its button and Git's take turns, each pressed only while its pane shows", async () => {
    await chat();
    fireEvent.click(screen.getByRole("button", { name: /^Git$/ }));
    await screen.findByRole("region", { name: "Git pane" });
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    expect(await screen.findByRole("region", { name: /^CLAUDE\.md for / })).toBeTruthy();
    expect(screen.queryByRole("region", { name: "Git pane" })).toBeNull();
    expect(pressed(/^Agent Instructions/)).toBe("true");
    expect(pressed(/^Git$/)).toBe("false");
    // Closing it shows nothing under it: the git pane gave it the room.
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    expect(room()).toBeNull();
    expect(screen.queryByRole("region", { name: "Git pane" })).toBeNull();
    // Git again takes the room from it.
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    await screen.findByRole("region", { name: /^CLAUDE\.md for / });
    fireEvent.click(screen.getByRole("button", { name: /^Git$/ }));
    await screen.findByRole("region", { name: "Git pane" });
    expect(room()).toBeNull();
    expect(pressed(/^Agent Instructions/)).toBe("false");
    expect(pressed(/^Git$/)).toBe("true");
  });

  test("another pane's button keeps the editor's unsaved text for its return, starring the button", async () => {
    await chat();
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    const pane = await screen.findByRole("region", { name: /^CLAUDE\.md for / });
    fireEvent.click(within(pane).getByRole("button", { name: "Edit" }));
    const box = await within(pane).findByRole("textbox");
    fireEvent.change(box, { target: { value: "# Typed, not saved" } });
    fireEvent.click(screen.getByRole("button", { name: /^Active agents/ }));
    await screen.findByRole("region", { name: "Active agents" });
    // No ask: the pane went, the text waits.
    expect(room()).toBeNull();
    expect(screen.getByRole("button", { name: /^Agent Instructions/ }).textContent).toBe("Agent Instructions *");
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    const back = await screen.findByRole("region", { name: /^CLAUDE\.md for / });
    expect((within(back).getByRole("textbox") as HTMLTextAreaElement).value).toBe("# Typed, not saved");
    // Its own close still asks, as before.
    fireEvent.click(within(back).getByRole("button", { name: "Close Agent Instructions" }));
    expect(useHive.getState().claudeMdLeaving).toBe(true);
    expect(room()).not.toBeNull();
  });

  test("Esc does what it does with any pane open: back to the hive, the room kept for the return", async () => {
    await chat();
    const view = useHive.getState().view;
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    const pane = await screen.findByRole("region", { name: /^CLAUDE\.md for / });
    fireEvent.keyDown(within(pane).getByRole("button", { name: "Close Agent Instructions" }), { key: "Escape" });
    // Not closed first, as a dialog is: the view went, asking nothing.
    expect(useHive.getState().view.kind).toBe("hive");
    expect(useHive.getState().claudeMdLeaving).toBe(false);
    act(() => useHive.setState({ view }));
    expect(await screen.findByRole("region", { name: /^CLAUDE\.md for / })).toBeTruthy();
  });

  test("a preview a session opens under it waits, unpressed, until it closes", async () => {
    await chat();
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    await screen.findByRole("region", { name: /^CLAUDE\.md for / });
    const project = useHive.getState().view.kind === "session" ? (useHive.getState().view as { project: string }).project : "";
    act(() => useHive.setState((s) => ({ sidePane: { ...s.sidePane, [project]: "preview" } })));
    expect(previewIsOpen(useHive.getState())).toBe(false);
    expect(pressed(/^Preview$/)).toBe("false");
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    expect(room()).toBeNull();
    expect(previewIsOpen(useHive.getState())).toBe(true);
  });

  test("its head has a close as the git pane's, not a dialog's Close with Esc", async () => {
    await chat();
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    const pane = await screen.findByRole("region", { name: /^CLAUDE\.md for / });
    expect(within(pane).queryByText("Esc")).toBeNull();
    for (const tab of ["Skills", "Agents"]) {
      fireEvent.click(within(screen.getByRole("tablist", { name: "Agent Instructions" })).getByRole("tab", { name: tab }));
      const shown = await screen.findByRole("region", { name: new RegExp(`^${tab} for `) });
      expect(within(shown).getByRole("button", { name: "Close Agent Instructions" })).toBeTruthy();
      expect(within(shown).queryByText("Esc")).toBeNull();
    }
  });

  test("kept per project as the other panes: another session of the project still shows it", async () => {
    await chat();
    const view = useHive.getState().view as { kind: "session"; project: string; session: string };
    const other = useHive.getState().overview!.tiles.find((t) => t.key === view.project)!.sessions.find((s) => s.id !== view.session)!.id;
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    await screen.findByRole("region", { name: /^CLAUDE\.md for / });
    act(() => useHive.setState({ view: { ...view, session: other } }));
    expect(await screen.findByRole("region", { name: /^CLAUDE\.md for / })).toBeTruthy();
    expect(pressed(/^Agent Instructions/)).toBe("true");
    // As the git pane does.
    fireEvent.click(screen.getByRole("button", { name: /^Git$/ }));
    await screen.findByRole("region", { name: "Git pane" });
    act(() => useHive.setState({ view }));
    expect(await screen.findByRole("region", { name: "Git pane" })).toBeTruthy();
    expect(room()).toBeNull();
  });

  // Review finding 5 (the user's choice, 2026-11-25): Esc typed in a side pane's text box does
  // nothing, so it neither stops a turn nor leaves the session from inside an editor.
  test("Esc in a side pane's text box leaves the turn and the view be", async () => {
    await chat();
    const view = useHive.getState().view;
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    const pane = await screen.findByRole("region", { name: /^CLAUDE\.md for / });
    fireEvent.click(within(pane).getByRole("button", { name: "Edit" }));
    fireEvent.keyDown(await within(pane).findByRole("textbox"), { key: "Escape" });
    expect(useHive.getState().view).toBe(view);
    fireEvent.click(screen.getByRole("button", { name: /^Git$/ }));
    const git = await screen.findByRole("region", { name: "Git pane" });
    fireEvent.keyDown(await within(git).findByRole("textbox", { name: /commit message/i }), { key: "Escape" });
    expect(useHive.getState().view).toBe(view);
    expect(fake.calls.some((c) => c.startsWith("interrupt"))).toBe(false);
  });

  test("it takes the side panes' width", async () => {
    await chat();
    act(() => useHive.setState((s) => ({ settings: { ...s.settings!, previewWidth: 450 } })));
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    const pane = await screen.findByRole("region", { name: /^CLAUDE\.md for / });
    expect(pane.style.getPropertyValue("--preview-width")).toBe("45%");
  });
});

// Accept & Save on a CLAUDE.md's, a skill's or an agent's card (the user's request of 2026-11-25):
// a third button that writes the file at once, offered only while the editor holds no unsaved text
// (the user's choice), so one click never writes what the card did not show.
describe("Accept & Save", () => {
  const ATLAS = "E:\\dev\\atlas";
  async function openChat(): Promise<string> {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await screen.findByRole("region", { name: "Conversation" });
    const view = useHive.getState().view;
    return view.kind === "session" ? view.session : "";
  }
  const claudeMd: Proposed = { kind: "claudeMd", file: "project", whole: true, what: "the whole of", before: "# Old\n", after: "# New\n", start: 0 };
  const skill: Proposed = { kind: "skill", file: { scope: "global", skill: "style", path: "SKILL.md" }, whole: true, what: "the whole of", before: "a", after: "b", start: 0 };
  const agent: Proposed = { kind: "agent", file: { scope: "project", name: "reviewer" }, new: true, before: "", after: "Review it.\n" };
  const cardOf = async () => (await screen.findAllByRole("button", { name: "Decline" }))[0]!.closest("section")!;

  test("a CLAUDE.md's card has Decline, Accept and Accept & Save; Accept & Save writes and opens no editor", async () => {
    const session = await openChat();
    let id = "";
    act(() => void (id = fake.live.propose(session, ATLAS, claudeMd).requestId));
    const card = await cardOf();
    expect([...card.querySelectorAll(".card-actions button")].map((b) => b.textContent)).toEqual(["Decline", "Accept", "Accept & Save"]);
    fireEvent.click(within(card).getByRole("button", { name: "Accept & Save" }));
    await waitFor(() => expect(fake.calls).toContain(`answerProposal ${session} ${id} true save`));
    await waitFor(() => expect(useHive.getState().instructionsSaved.at(-1)?.saved).toEqual({ kind: "claudeMd", file: "project" }));
    expect(useHive.getState().claudeMdOpen).toBeNull();
    expect(useHive.getState().claudeMdEdits).toEqual([]);
  });

  test("a skill's and an agent's card have it too; a note's does not", async () => {
    const session = await openChat();
    for (const change of [skill, agent]) {
      act(() => void fake.live.propose(session, ATLAS, change));
      const card = await cardOf();
      expect(within(card).getByRole("button", { name: "Accept & Save" })).toBeTruthy();
      fireEvent.click(within(card).getByRole("button", { name: "Decline" }));
      await waitFor(() => expect(screen.queryAllByRole("button", { name: "Decline" })).toHaveLength(0));
    }
    act(() => void fake.live.propose(session, ATLAS, { kind: "notes", before: "", after: "# Notes" }));
    const card = await cardOf();
    expect(within(card).queryByRole("button", { name: "Accept & Save" })).toBeNull();
  });

  test("off while the editor holds unsaved text, saying why; Accept still puts it beside that text", async () => {
    const session = await openChat();
    act(() => useHive.getState().setClaudeMdHeld(ATLAS, true));
    act(() => void fake.live.propose(session, ATLAS, claudeMd));
    const card = await cardOf();
    expect(within(card).queryByRole("button", { name: "Accept & Save" })).toBeNull();
    expect(card.textContent).toContain("Accept & Save is off: the editor holds unsaved changes.");
    // Another editor's unsaved text is no bar.
    act(() => void fake.live.propose(session, ATLAS, skill));
    await waitFor(() => expect(screen.getAllByRole("button", { name: "Accept & Save" })).toHaveLength(1));
  });

  // Review finding 1: the global file is every project's, so another project's unsaved text in
  // that editor turns Accept & Save off for a change to it; for this project's file it does not.
  test("another project's unsaved text turns it off for a global file only", async () => {
    const session = await openChat();
    act(() => useHive.getState().setClaudeMdHeld("E:\\dev\\cinder", true));
    act(() => void fake.live.propose(session, ATLAS, { ...claudeMd, file: "global" }));
    let card = await cardOf();
    expect(within(card).queryByRole("button", { name: "Accept & Save" })).toBeNull();
    fireEvent.click(within(card).getByRole("button", { name: "Decline" }));
    await waitFor(() => expect(screen.queryAllByRole("button", { name: "Decline" })).toHaveLength(0));
    act(() => void fake.live.propose(session, ATLAS, claudeMd));
    card = await cardOf();
    expect(within(card).getByRole("button", { name: "Accept & Save" })).toBeTruthy();
    fireEvent.click(within(card).getByRole("button", { name: "Decline" }));
    await waitFor(() => expect(screen.queryAllByRole("button", { name: "Decline" })).toHaveLength(0));
    // A global skill and a global agent alike; a project's own is that project's alone.
    act(() => useHive.getState().setSkillsHeld("E:\\dev\\cinder", true));
    act(() => void fake.live.propose(session, ATLAS, skill));
    card = await cardOf();
    expect(within(card).queryByRole("button", { name: "Accept & Save" })).toBeNull();
    fireEvent.click(within(card).getByRole("button", { name: "Decline" }));
    await waitFor(() => expect(screen.queryAllByRole("button", { name: "Decline" })).toHaveLength(0));
    act(() => useHive.getState().setAgentsHeld("E:\\dev\\cinder", true));
    act(() => void fake.live.propose(session, ATLAS, { ...agent, file: { scope: "global", name: "reviewer" } }));
    card = await cardOf();
    expect(within(card).queryByRole("button", { name: "Accept & Save" })).toBeNull();
    fireEvent.click(within(card).getByRole("button", { name: "Decline" }));
    await waitFor(() => expect(screen.queryAllByRole("button", { name: "Decline" })).toHaveLength(0));
    act(() => void fake.live.propose(session, ATLAS, agent));
    card = await cardOf();
    expect(within(card).getByRole("button", { name: "Accept & Save" })).toBeTruthy();
  });

  // Review finding 6: the card's line names Accept & Save only while it is offered.
  test("the card's line names Accept & Save only while it is offered", async () => {
    const session = await openChat();
    act(() => void fake.live.propose(session, ATLAS, claudeMd));
    let card = await cardOf();
    expect(card.textContent).toContain("Accept & Save writes the file now.");
    fireEvent.click(within(card).getByRole("button", { name: "Decline" }));
    await waitFor(() => expect(screen.queryAllByRole("button", { name: "Decline" })).toHaveLength(0));
    act(() => useHive.getState().setClaudeMdHeld(ATLAS, true));
    act(() => void fake.live.propose(session, ATLAS, claudeMd));
    card = await cardOf();
    expect(card.textContent).not.toContain("Accept & Save writes the file now.");
  });

  // Review finding 4: two writes that land together each reach the editor: both files read again.
  test("two Accept & Saves that land together each read their file again", async () => {
    await openChat();
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    await screen.findByRole("region", { name: /^CLAUDE\.md for / });
    const reads = (which: string) => fake.calls.filter((c) => c.startsWith(`claudeMdRead ${which}`)).length;
    await waitFor(() => expect(reads("project")).toBe(1));
    await waitFor(() => expect(reads("global")).toBe(1));
    act(() => {
      fake.emitInstructionsSaved({ project: ATLAS, saved: { kind: "claudeMd", file: "project" } });
      fake.emitInstructionsSaved({ project: ATLAS, saved: { kind: "claudeMd", file: "global" } });
    });
    await waitFor(() => expect(reads("project")).toBe(2));
    await waitFor(() => expect(reads("global")).toBe(2));
  });

  test("an open CLAUDE.md editor with nothing unsaved reads the file again once it is written", async () => {
    const session = await openChat();
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    await screen.findByRole("region", { name: /^CLAUDE\.md for / });
    await waitFor(() => expect(fake.calls.filter((c) => c.startsWith("claudeMdRead project")).length).toBe(1));
    act(() => void fake.live.propose(session, ATLAS, claudeMd));
    fireEvent.click(within(await cardOf()).getByRole("button", { name: "Accept & Save" }));
    await waitFor(() => expect(fake.calls.filter((c) => c.startsWith("claudeMdRead project")).length).toBe(2));
  });
});

// The skills list: a skill whose file holds unsaved text says so on its own row, so it shows while
// its files are folded away (the user's report of 2026-11-25: nothing showed until it was opened).
describe("the skills list", () => {
  test("a folded skill holding unsaved text reads as unsaved; saved again, it does not", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    fireEvent.click(within(await screen.findByRole("tablist", { name: "Agent Instructions" })).getByRole("tab", { name: "Skills" }));
    const pane = await screen.findByRole("region", { name: /^Skills for / });
    fireEvent.click(await within(pane).findByRole("button", { name: "style" }));
    fireEvent.click(within(pane).getByRole("button", { name: "Edit" }));
    fireEvent.change(await within(pane).findByRole("textbox"), { target: { value: "# Style, typed" } });
    // Another skill opened: style's files fold away, and its row keeps the sign.
    fireEvent.click(within(pane).getByRole("button", { name: "local" }));
    await waitFor(() => expect(within(pane).queryByRole("list", { name: "Files of style" })).toBeNull());
    const style = within(pane).getByRole("button", { name: "style, unsaved" });
    expect(style.className).toContain("unsaved");
    expect(within(pane).getByRole("button", { name: "local" }).className).not.toContain("unsaved");
    // Back, and Save: the sign goes.
    fireEvent.click(style);
    fireEvent.click(await within(pane).findByRole("button", { name: "Save" }));
    await waitFor(() => expect(within(pane).getByRole("button", { name: "style" }).className).not.toContain("unsaved"));
  });
});

// One git status for the Git button's menu, the git pane and the dock (deferred from 7b.34, review
// finding 5): each read on its own, so their counts could disagree and git ran three times.
describe("one git status", () => {
  test("asks while a read runs share one read after it, which sees what came before them", async () => {
    let finish: (() => void) | null = null;
    let calls = 0;
    const real = fake.gitStatus.bind(fake);
    fake.gitStatus = async (root) => {
      calls += 1;
      if (calls === 1) await new Promise<void>((done) => (finish = done));
      return real(root);
    };
    const read = useHive.getState().readGit;
    const first = read("E:\\r");
    // A change lands while the first read runs; the asks after it must see it.
    fake.git.status = { ...fake.git.status!, ahead: 7 };
    const second = read("E:\\r");
    const third = read("E:\\r");
    expect(second).toBe(third);
    await waitFor(() => expect(finish).not.toBeNull());
    expect(calls).toBe(1);
    finish!();
    expect(await first).toBeNull();
    expect(await second).toBeNull();
    expect(calls).toBe(2);
    expect(useHive.getState().gitRepos["E:\\r"]?.status?.ahead).toBe(7);
    // Once both are done, the next ask reads at once.
    await read("E:\\r");
    expect(calls).toBe(3);
  });

  test("a read that fails says why and keeps the last status", async () => {
    const read = useHive.getState().readGit;
    await read("E:\\r");
    const was = useHive.getState().gitRepos["E:\\r"];
    fake.gitStatus = async () => {
      throw "a lock is held";
    };
    expect(await read("E:\\r")).toBe("a lock is held");
    expect(useHive.getState().gitRepos["E:\\r"]).toBe(was);
  });

  // Review finding 8: History reads its log again at the pane's own reads, not at every read the
  // dock or the menu shares with it.
  test("History reads its log again at the pane's own reads, not the dock's or the menu's", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    act(() => useHive.getState().setGitOpen(true));
    const pane = await screen.findByRole("region", { name: "Git pane" });
    fireEvent.click(within(pane).getByRole("tab", { name: /^History/ }));
    const logs = () => fake.calls.filter((c) => c.startsWith("gitLog")).length;
    await waitFor(() => expect(logs()).toBeGreaterThan(0));
    const root = Object.keys(useHive.getState().gitRepos)[0]!;
    const before = logs();
    // Reads the dock or the menu asks for.
    await act(() => useHive.getState().readGit(root));
    await act(() => useHive.getState().readGit(root));
    expect(logs()).toBe(before);
    // The pane's own.
    fireEvent.click(within(pane).getByRole("button", { name: "Read the repository again" }));
    await waitFor(() => expect(logs()).toBe(before + 1));
    // Re-review RR1: a read that finds the head moved (the menu's Pull) reads it again too.
    fake.git.status = { ...fake.git.status!, head: "1111111" };
    await act(() => useHive.getState().readGit(root));
    await waitFor(() => expect(logs()).toBe(before + 2));
  });

  // Third round C: a pane act that moves the head reads the log once, not twice. D: a shared read
  // that finds the counts against the upstream changed (the menu's Fetch, Push) reads it again,
  // for its origin labels.
  test("History reads its log once per pane act, and again when the upstream counts move", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    act(() => useHive.getState().setGitOpen(true));
    const pane = await screen.findByRole("region", { name: "Git pane" });
    fireEvent.click(within(pane).getByRole("tab", { name: /^History/ }));
    const logs = () => fake.calls.filter((c) => c.startsWith("gitLog")).length;
    await within(pane).findByRole("list", { name: "Commits" });
    const before = logs();
    fireEvent.click(within(pane).getByRole("button", { name: "main" }));
    const menu = await within(pane).findByRole("menu", { name: "Branches" });
    fireEvent.click(await within(menu).findByRole("menuitemradio", { name: "feature/git-pane" }));
    await waitFor(() => expect(useHive.getState().gitRepos[Object.keys(useHive.getState().gitRepos)[0]!]?.status?.branch).toBe("feature/git-pane"));
    await act(() => new Promise((done) => setTimeout(done, 50)));
    expect(logs()).toBe(before + 1);
    const root = Object.keys(useHive.getState().gitRepos)[0]!;
    fake.git.status = { ...fake.git.status!, behind: fake.git.status!.behind + 3 };
    await act(() => useHive.getState().readGit(root));
    await waitFor(() => expect(logs()).toBe(before + 2));
  });

  // Re-review RR3: Esc on a checkbox in a pane is not typing: it does what Esc does elsewhere.
  test("Esc on a checkbox in a side pane still goes back", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    act(() => useHive.getState().setGitOpen(true));
    const pane = await screen.findByRole("region", { name: "Git pane" });
    fireEvent.click(within(pane).getByRole("tab", { name: /^Tags/ }));
    const box = await within(pane).findByRole("checkbox", { name: /Annotated/ });
    act(() => box.focus());
    fireEvent.keyDown(box, { key: "Escape" });
    expect(useHive.getState().view.kind).toBe("hive");
  });

  test("a commit in the pane changes the dock's count at once, with no read of its own", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    act(() => useHive.getState().setGitOpen(true));
    const pane = await screen.findByRole("region", { name: "Git pane" });
    const count = () => {
      const st = fake.git.status!;
      return st.staged.length + st.changed.length + st.conflicted.length;
    };
    const before = count();
    expect(before).toBeGreaterThan(0);
    const summary = await screen.findByRole("button", { name: /^Open git: / });
    expect(summary.getAttribute("aria-label")).toContain(`${before} change`);
    const staged = fake.git.status!.staged.length;
    expect(staged).toBeGreaterThan(0);
    fireEvent.change(within(pane).getByRole("textbox", { name: /commit message/i }), { target: { value: "A commit" } });
    const reads = fake.calls.filter((c) => c.startsWith("gitStatus")).length;
    fireEvent.click(within(pane).getByRole("button", { name: /^Commit/ }));
    await waitFor(() => expect(screen.getByRole("button", { name: /^Open git: / }).getAttribute("aria-label")).toContain(`${before - staged} change`));
    // One read after the commit served the pane and the dock both.
    expect(fake.calls.filter((c) => c.startsWith("gitStatus")).length).toBe(reads + 1);
  });
});

// One quick-menu hook for the Commands arrow, the Git arrow and More (deferred from 7b.34, review
// finding 10 and RR2): the Commands menu and More lacked RR2's rule, so a dialog opened over one of
// them, taking the focus, lost its first Esc to the menu.
describe("one quick-menu hook", () => {
  const PROJECT = "E:\\dev\\atlas";
  const outside = () => {
    const other = document.createElement("button");
    document.body.appendChild(other);
    return other;
  };

  test("the Commands menu closes as the focus goes elsewhere, and leaves Esc to what took it", () => {
    act(() => useHive.setState({ notes: { [PROJECT]: projectNotes("", null, { commands: [{ name: "build", command: "run build", description: "" }] }) } }));
    render(<CommandsButton project={PROJECT} />);
    fireEvent.click(screen.getByRole("button", { name: "Run a command" }));
    expect(screen.getByRole("menu", { name: "Run a command" })).toBeTruthy();
    expect(useHive.getState().quickMenu).toBe(true);
    const dialog = outside();
    act(() => dialog.focus());
    expect(screen.queryByRole("menu", { name: "Run a command" })).toBeNull();
    expect(useHive.getState().quickMenu).toBe(false);
    // Esc now reaches what has the focus: the menu took it on the window's capture before.
    const seen = vi.fn();
    dialog.addEventListener("keydown", seen);
    fireEvent.keyDown(dialog, { key: "Escape" });
    expect(seen).toHaveBeenCalled();
  });

  test("More closes as the focus goes elsewhere too; Esc in it closes it, the button taking the focus", () => {
    render(<HeaderMore project={PROJECT} canFocus />);
    const more = screen.getByRole("button", { name: /^More/ });
    fireEvent.click(more);
    const menu = screen.getByRole("menu", { name: "More" });
    fireEvent.keyDown(within(menu).getAllByRole("menuitemcheckbox")[0]!, { key: "Escape" });
    expect(screen.queryByRole("menu", { name: "More" })).toBeNull();
    expect(document.activeElement).toBe(more);
    fireEvent.click(more);
    act(() => outside().focus());
    expect(screen.queryByRole("menu", { name: "More" })).toBeNull();
  });
});

// The pane's tabs: a running agent's has a pulsing dot, an ended one's is dimmed with a mark for how
// it ended (the user's choice, 2026-11-25), so the two read apart without switching tabs.
describe("the pane's tabs", () => {
  test("running and ended agents' tabs read apart", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    await act(() => fake.live.warm({ session: SESSION, cwd: "E:/dev/cinder", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
    fireEvent.click(screen.getByRole("button", { name: /^Active agents/ }));
    const region = await screen.findByRole("region", { name: "Active agents" });
    const at = Date.now();
    const agents = [
      { ...run("cinder-s1", "running"), startedMs: at - 1_000 },
      { ...run("cinder-s2", "done"), startedMs: at - 2_000 },
      { ...run("cinder-s3", "failed"), startedMs: at - 3_000 },
      { ...run("cinder-s4", "stopped"), startedMs: at - 4_000 },
    ];
    act(() => fake.live.emitState({ ...fake.live.liveState(SESSION)!, agents, revision: 5000 }));
    const tabs = within(region)
      .getAllByRole("tab")
      .filter((t) => /qwen/.test(t.textContent ?? ""));
    expect(tabs).toHaveLength(4);
    const [running, done, failed, stopped] = tabs.map((t) => ({ tab: t.parentElement!, dot: t.querySelector(".agent-dot.running"), mark: t.querySelector(".agent-mark")?.textContent }));
    expect(running!.dot).not.toBeNull();
    expect(running!.tab.classList.contains("ended")).toBe(false);
    expect(running!.mark).toBeUndefined();
    for (const [ended, mark] of [
      [done!, "✓"],
      [failed!, "!"],
      [stopped!, "■"],
    ] as const) {
      expect(ended.tab.classList.contains("ended")).toBe(true);
      expect(ended.dot).toBeNull();
      expect(ended.mark).toBe(mark);
    }
  });
});
