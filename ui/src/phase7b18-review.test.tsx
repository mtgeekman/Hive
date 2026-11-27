// Phase 7b.18's review: each test names the finding it pins.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import hljs from "highlight.js/lib/core";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { App } from "./App";
import { type Attached, forgetSent, rememberSent, SENT_KEPT_CHARS, sentAttached } from "./chat/Attached";
import { highlight, highlightOnce, HIGHLIGHT_KEPT_CHARS } from "./chat/code";
import { CleanupDialog } from "./chrome/Cleanup";
import { forgetAway } from "./chrome/ClaudeMd";
import { forgetSkillsAway, SkillsPane } from "./chrome/Skills";
import { createFake, type Fake } from "./fake";
import type { Overview, SessionSummary } from "./generated/core";
import { setIpc } from "./ipc";
import { previewCovered, useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
const PROJECT = "E:/p";
let fake: Fake;

beforeEach(async () => {
  useHive.setState(initial, true);
  forgetAway();
  forgetSkillsAway();
  forgetSent();
  fake = createFake();
  setIpc(fake);
  await act(async () => {
    useHive.setState({ settings: fake.settingsState });
    await Promise.resolve();
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const summary = (id: string) => ({ id, title: id, lastPrompt: null, modifiedMs: 0, live: "notLive" }) as SessionSummary;

describe("finding 3: a move that went only part of the way", () => {
  test("shows what went, says what did not, leaves a view on a gone session, and can go again", async () => {
    const tile = { key: PROJECT, sessions: [summary("kept")] };
    const overview = { revision: 99, chat: { folder: "", folders: [] }, tiles: [tile] } as unknown as Overview;
    const asked: string[][] = [];
    setIpc({
      ...fake,
      deleteSessions: async (_key: string, ids: string[]) => {
        asked.push(ids);
        return { overview, problem: "the move to the Recycle Bin was stopped, so some may remain" };
      },
    } as never);
    const opened = vi.fn();
    act(() => useHive.setState({ view: { kind: "session", project: PROJECT, session: "gone" }, openSession: opened }));
    const problem = await useHive.getState().deleteSessions(PROJECT, ["gone", "kept"]);
    expect(problem).toMatch(/was stopped/);
    expect(useHive.getState().overview?.tiles[0]?.sessions.map((s) => s.id)).toEqual(["kept"]);
    expect(opened).toHaveBeenCalledWith(PROJECT, "kept");
  });

  test("a view on a session that stayed does not move", async () => {
    const overview = { revision: 99, chat: { folder: "", folders: [] }, tiles: [{ key: PROJECT, sessions: [summary("stayed")] }] } as unknown as Overview;
    setIpc({ ...fake, deleteSessions: async () => ({ overview, problem: "stopped" }) } as never);
    const opened = vi.fn();
    act(() => useHive.setState({ view: { kind: "session", project: PROJECT, session: "stayed" }, openSession: opened }));
    await useHive.getState().deleteSessions(PROJECT, ["stayed"]);
    expect(opened).not.toHaveBeenCalled();
  });

  test("a whole refusal still comes back as its words, and nothing moves on the screen", async () => {
    setIpc({ ...fake, deleteSessions: async () => Promise.reject(new Error("the session is live")) } as never);
    act(() => useHive.setState({ view: { kind: "session", project: PROJECT, session: "s" } }));
    expect(await useHive.getState().deleteSessions(PROJECT, ["s"])).toMatch(/is live/);
    expect(useHive.getState().view).toEqual({ kind: "session", project: PROJECT, session: "s" });
  });
});

describe("finding 4: a CLAUDE.md card accepted over the skills pane", () => {
  test("the two panes do not both count as open", async () => {
    await useHive.getState().start();
    // The view first: a move to a place opens what that place kept (items 190, 193).
    act(() => useHive.setState({ view: { kind: "session", project: PROJECT, session: "s" } }));
    act(() => useHive.setState({ skillsOpen: PROJECT }));
    act(() => fake.emitClaudeMdEdit({ project: PROJECT, file: "project", text: "from a card" }));
    expect(useHive.getState().claudeMdOpen).toBe(PROJECT);
    expect(useHive.getState().skillsOpen).toBeNull();
  });
});

describe("finding 5: Esc and the clean-up dialog", () => {
  test("closes the dialog first, leaving a pane behind it open", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByRole("textbox", { name: "Message" });
    const project = useHive.getState().view as { project: string };
    act(() => useHive.setState({ skillsOpen: project.project, cleanup: { project: project.project, session: null } }));
    fireEvent.keyDown(window, { key: "Escape" });
    expect(useHive.getState().cleanup).toBeNull();
    expect(useHive.getState().skillsOpen).toBe(project.project);
  });
});

describe("finding 7: the clean-up dialog and a change of view", () => {
  test("it goes with its project, or the next project's preview stays hidden", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByRole("textbox", { name: "Message" });
    const here = useHive.getState().view as { project: string };
    act(() => useHive.setState({ cleanup: { project: here.project, session: null } }));
    expect(previewCovered(useHive.getState())).toBe(true);
    act(() => useHive.setState({ view: { kind: "session", project: "E:/another", session: "other" } }));
    expect(useHive.getState().cleanup).toBeNull();
  });
});

describe("finding 9: the skills pane and the Focus view", () => {
  test("it closes on the way to the same project's Focus view, which does not draw it", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByRole("textbox", { name: "Message" });
    const here = useHive.getState().view as { project: string };
    act(() => useHive.setState({ skillsOpen: here.project }));
    act(() => useHive.setState({ view: { kind: "focus", project: here.project } as never }));
    expect(useHive.getState().skillsOpen).toBeNull();
  });
});

describe("finding 6: a skill's file changed on disk", () => {
  async function refused() {
    // The view first: a move to a place opens what that place kept (items 190, 193).
    act(() => useHive.setState({ view: { kind: "session", project: PROJECT, session: "s" } }));
    act(() => useHive.setState({ skillsOpen: PROJECT }));
    render(<SkillsPane project={PROJECT} name="p" />);
    const region = await screen.findByRole("region", { name: "Skills for p" });
    fireEvent.click(await within(region).findByRole("button", { name: "style" }));
    fireEvent.click(await within(region).findByRole("button", { name: "run.sh" }));
    const box = (await within(region).findByRole("textbox", { name: "run.sh of style" })) as HTMLTextAreaElement;
    fireEvent.change(box, { target: { value: "mine" } });
    fake.skillFiles["global/style/run.sh"] = { ...fake.skillFiles["global/style/run.sh"]!, text: "theirs", version: "9" };
    fireEvent.click(within(region).getByRole("button", { name: "Save" }));
    await within(region).findByRole("alert");
    return { region, box };
  }

  test("a refused Save offers the file as it is now, and Undo brings back what was typed", async () => {
    const { region, box } = await refused();
    fireEvent.click(within(region).getByRole("button", { name: "Load the file again" }));
    await waitFor(() => expect(box.value).toBe("theirs"));
    expect(within(region).queryByRole("alert")).toBeNull();
    fireEvent.click(within(region).getByRole("button", { name: "Undo" }));
    await waitFor(() => expect(box.value).toBe("mine"));
  });

  test("after loading it, Save goes with the version just read", async () => {
    const { region, box } = await refused();
    fireEvent.click(within(region).getByRole("button", { name: "Load the file again" }));
    await waitFor(() => expect(box.value).toBe("theirs"));
    fireEvent.change(box, { target: { value: "merged" } });
    fireEvent.click(within(region).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(fake.skillFiles["global/style/run.sh"]!.text).toBe("merged"));
  });
});

describe("finding 8: colouring an editor's text", () => {
  test("leaves what the chat's code blocks keep, however much is typed", () => {
    const language = "python";
    const chat = "x = 'the chat keeps this'\n";
    highlight(chat, language);
    const spy = vi.spyOn(hljs, "highlight");
    const big = "y = 1\n".repeat(8_000);
    const rounds = Math.ceil(HIGHLIGHT_KEPT_CHARS / big.length) + 2;
    for (let i = 0; i < rounds; i += 1) expect(highlightOnce(`${big}# ${i}`, language)).toContain("hljs-");
    expect(spy).toHaveBeenCalledTimes(rounds);
    highlight(chat, language);
    expect(spy).toHaveBeenCalledTimes(rounds);
  });

  test("keeps the same limits: too long, or a language not bundled, stays plain", () => {
    expect(highlightOnce("x".repeat(60_000), "python")).toBeNull();
    expect(highlightOnce("x = 1", null)).toBeNull();
    expect(highlightOnce("x = 1", "nothing")).toBeNull();
  });
});

describe("finding 10: what sent rows keep", () => {
  const image = (chars: number): Attached[] => [{ name: "image.png", attachment: { kind: "image", mediaType: "image/png", data: "A".repeat(chars) } }];

  test("is bounded across sessions, the oldest going first", () => {
    const each = Math.ceil(SENT_KEPT_CHARS / 3);
    for (const session of ["a", "b", "c", "d"]) rememberSent(session, "see", image(each));
    expect(sentAttached("a", "see")).toBeNull();
    expect(sentAttached("d", "see")).not.toBeNull();
  });

  test("the newest stays whatever its size, since its row is showing", () => {
    rememberSent("a", "huge", image(SENT_KEPT_CHARS + 1));
    expect(sentAttached("a", "huge")).not.toBeNull();
  });

  test("text counts as an image does", () => {
    const paste = (chars: number): Attached[] => [{ name: "Pasted text", attachment: { kind: "text", title: "Pasted text", text: "x".repeat(chars) } }];
    rememberSent("a", "one", paste(SENT_KEPT_CHARS));
    rememberSent("b", "two", paste(SENT_KEPT_CHARS));
    expect(sentAttached("a", "one")).toBeNull();
  });
});

describe("the fake's clean-up answers as the shell does", () => {
  test("the dialog closes on a whole move", async () => {
    act(() => useHive.setState({ cleanup: { project: PROJECT, session: "s" } }));
    render(<CleanupDialog project={PROJECT} sessions={[summary("s")]} />);
    fireEvent.click(screen.getByRole("button", { name: "Move 1 to the Recycle Bin" }));
    await waitFor(() => expect(useHive.getState().cleanup).toBeNull());
  });
});

describe("re-review", () => {
  async function inSession() {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByRole("textbox", { name: "Message" });
    return (useHive.getState().view as { project: string }).project;
  }

  test("1: Esc closes the commands dialog before a pane behind it", async () => {
    const project = await inSession();
    act(() => useHive.setState({ skillsOpen: project, commandsOpen: project }));
    fireEvent.keyDown(window, { key: "Escape" });
    expect(useHive.getState().commandsOpen).toBeNull();
    expect(useHive.getState().skillsOpen).toBe(project);
  });

  test("2: what stopped a move is still said when the dialog has gone", async () => {
    const project = await inSession();
    const now = await fake.overview();
    const overview = { ...now, tiles: now.tiles.map((t) => (t.key === project ? { ...t, sessions: [] } : t)) };
    setIpc({ ...fake, deleteSessions: async () => ({ overview, problem: "a file was locked" }) } as never);
    const view = useHive.getState().view as { session: string };
    act(() => useHive.setState({ cleanup: { project, session: view.session } }));
    await act(async () => {
      await useHive.getState().deleteSessions(project, [view.session]);
    });
    expect(useHive.getState().cleanup).toBeNull();
    expect(useHive.getState().error).toBe("a file was locked");
  });

  test("2: with the dialog still open it says so there, and not twice", async () => {
    const overview = { revision: 99, chat: { folder: "", folders: [] }, tiles: [{ key: PROJECT, sessions: [summary("s")] }] } as unknown as Overview;
    setIpc({ ...fake, deleteSessions: async () => ({ overview, problem: "a file was locked" }) } as never);
    act(() => useHive.setState({ cleanup: { project: PROJECT, session: "s" }, view: { kind: "session", project: PROJECT, session: "s" } }));
    expect(await useHive.getState().deleteSessions(PROJECT, ["s"])).toBe("a file was locked");
    expect(useHive.getState().error).toBeNull();
  });

  test("3: the clean-up dialog closes on the way to the same project's Focus view", async () => {
    const project = await inSession();
    act(() => useHive.setState({ cleanup: { project, session: null } }));
    act(() => useHive.setState({ view: { kind: "focus", project } as never }));
    expect(useHive.getState().cleanup).toBeNull();
  });

  test("5: a skill's change arriving in the Focus view waits, with no pane to open", async () => {
    await useHive.getState().start();
    act(() => useHive.setState({ view: { kind: "focus", project: PROJECT } as never }));
    act(() => fake.emitSkillEdit({ project: PROJECT, file: { scope: "global", skill: "style", path: "run.sh" }, text: "x" }));
    expect(useHive.getState().skillsOpen).toBeNull();
    expect(useHive.getState().skillsHeld[PROJECT]).toBe(true);
    expect(useHive.getState().skillEdits[0]?.text).toBe("x");
  });
});
