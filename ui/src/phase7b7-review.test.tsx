// Phase 7b.7's code review: each test names the finding it pins.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { createFake, type Fake, projectNotes } from "./fake";
import type { ProjectNotes } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { attach, forgetScreens, input, type Screen, setScreenMaker, show } from "./terminal/terminals";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const NOW = Date.now();
const key = (name: string) => `E:\\dev\\${name}`;
const head = () => screen.getByRole("heading", { level: 1 }).closest(".project-head") as HTMLElement;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: NOW });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

/** A screen in place of xterm's; `drawn` false keeps what it is written undrawn, as a slow replay. */
class FakeScreen implements Screen {
  readonly element = document.createElement("div");
  readonly cols = 100;
  readonly rows = 20;
  constructor(private readonly drawn = true) {}
  show() {
    return true;
  }
  fit() {
    return false;
  }
  write(_data: Uint8Array | string, done?: () => void) {
    if (this.drawn) done?.();
  }
  onData() {}
  onKey() {}
  selection() {
    return "";
  }
  clearSelection() {}
  focus() {}
  refresh() {}
}

async function atlas() {
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
}

describe("Phase 7b.7 review", () => {
  test("F1: a jump to a message is taken once, so a transcript shown again does not jump again", async () => {
    await atlas();
    await waitFor(() => expect(useHive.getState().messages["atlas-s0"]?.length ?? 0).toBeGreaterThan(2));
    const newest = useHive.getState().messages["atlas-s0"]!.at(-1)!;
    await act(() => useHive.getState().jumpTo("atlas-s0", newest));
    // Its row was scrolled to: nothing is left for a transcript mounted later to replay.
    await waitFor(() => expect(useHive.getState().jump).toBeNull());
  });

  test("F4: a Run in terminal whose shell did not start is not typed when a later start succeeds", async () => {
    forgetScreens();
    setScreenMaker(async () => new FakeScreen());
    fake.notesState[key("atlas")] = projectNotes("# Atlas", null, {
      commands: [{ name: "test", command: "cargo test", description: "" }],
    });
    const start = fake.terminalStart;
    let refused = false;
    vi.spyOn(fake, "terminalStart").mockImplementation((...args) => {
      if (!refused) {
        refused = true;
        return Promise.reject(new Error("pwsh is not on PATH"));
      }
      return start(...args);
    });
    await atlas();
    fireEvent.click(within(head()).getByRole("button", { name: "Notes" }));
    const panel = await screen.findByRole("region", { name: "Notes for atlas" });
    fireEvent.click(within(panel).getByRole("tab", { name: "Commands" }));
    fireEvent.click(within(panel).getByRole("button", { name: "test" }));
    fireEvent.click(within(panel).getByRole("button", { name: "Run in terminal" }));
    expect(await screen.findByRole("alert")).toBeDefined();
    // The user starts the terminal later, from the dock's key.
    act(() => useHive.getState().toggleDock());
    act(() => useHive.getState().toggleDock());
    await waitFor(() => expect(useHive.getState().terminals[key("atlas")]?.state.kind).toBe("running"));
    await new Promise((r) => setTimeout(r, 50));
    expect(fake.calls.filter((c) => c.startsWith(`terminalWrite ${key("atlas")}`))).toEqual([]);
  });

  test("RR1: a second Run whose start lost to the first is still typed once the shell runs", async () => {
    await twoRuns();
    await waitFor(() => expect(fake.calls.filter((c) => c.startsWith(`terminalWrite ${key("atlas")}`))).toHaveLength(1));
    expect(fake.calls.filter((c) => c.startsWith(`terminalStart ${key("atlas")}`))).toHaveLength(2);
  });

  test("T3: the start that lost says nothing over the shell that won", async () => {
    // The refusal answers after the start that won has answered.
    const start = fake.terminalStart;
    vi.spyOn(fake, "terminalStart").mockImplementation((...args) =>
      start(...args).catch(async (e: unknown) => {
        await new Promise((r) => setTimeout(r, 20));
        throw e;
      }),
    );
    await twoRuns();
    await waitFor(() => expect(fake.calls.filter((c) => c.startsWith(`terminalWrite ${key("atlas")}`))).toHaveLength(1));
    await new Promise((r) => setTimeout(r, 50));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  test("T2: a jump whose page did not load is not kept for a later scroll", async () => {
    await atlas();
    await waitFor(() => expect(useHive.getState().messages["atlas-s0"]?.length ?? 0).toBeGreaterThan(2));
    const oldest = useHive.getState().messages["atlas-s0"]![0]!;
    vi.spyOn(fake, "backTo").mockRejectedValue("the transcript could not be read");
    await act(() => useHive.getState().jumpTo("atlas-s0", oldest));
    expect(useHive.getState().jump).toBeNull();
  });

  /** Run in terminal clicked twice before the shell runs: two starts, the second refused. */
  async function twoRuns() {
    forgetScreens();
    // A slow screen load, as xterm's first, and the running state arriving after the refusal.
    setScreenMaker(async () => {
      await new Promise((r) => setTimeout(r, 30));
      return new FakeScreen();
    });
    fake.notesState[key("atlas")] = projectNotes("# Atlas", null, {
      commands: [{ name: "test", command: "cargo test", description: "" }],
    });
    const listen = fake.onTerminalState.bind(fake);
    vi.spyOn(fake, "onTerminalState").mockImplementation((h) => listen((info) => void setTimeout(() => h(info), 20)));
    await atlas();
    fireEvent.click(within(head()).getByRole("button", { name: "Notes" }));
    const panel = await screen.findByRole("region", { name: "Notes for atlas" });
    fireEvent.click(within(panel).getByRole("tab", { name: "Commands" }));
    fireEvent.click(within(panel).getByRole("button", { name: "test" }));
    const run = within(panel).getByRole("button", { name: "Run in terminal" });
    fireEvent.click(run);
    await act(() => new Promise((r) => setTimeout(r, 5)));
    fireEvent.click(run);
    await waitFor(() => expect(useHive.getState().terminals[key("atlas")]?.state.kind).toBe("running"));
  }

  test("RR4: a jump whose page was still loading when the view moved is not kept for a later visit", async () => {
    await atlas();
    await waitFor(() => expect(useHive.getState().messages["atlas-s0"]?.length ?? 0).toBeGreaterThan(2));
    const oldest = useHive.getState().messages["atlas-s0"]![0]!;
    const backTo = fake.backTo.bind(fake);
    let release: () => void = () => {};
    const held = new Promise<void>((r) => (release = r));
    vi.spyOn(fake, "backTo").mockImplementation(async (...args) => {
      await held;
      return backTo(...args);
    });
    const jumped = useHive.getState().jumpTo("atlas-s0", oldest);
    await waitFor(() => expect(fake.backTo).toHaveBeenCalled());
    act(() => useHive.getState().back());
    await waitFor(() => expect(useHive.getState().view.kind).toBe("hive"));
    release();
    await act(() => jumped);
    expect(useHive.getState().jump).toBeNull();
  });

  test("F5: a line typed for Run in terminal is not dropped while a reload's replay is drawn", async () => {
    forgetScreens();
    setScreenMaker(async () => new FakeScreen(false));
    fake.terminal.seed(key("atlas"), "kept output\r\n");
    await show(key("atlas"), document.createElement("div"));
    void attach(key("atlas"));
    await waitFor(() => expect(fake.calls).toContain(`terminalAttach ${key("atlas")}`));
    await input(key("atlas"), "cargo test\r");
    await waitFor(() => expect(fake.calls).toContain(`terminalWrite ${key("atlas")} "cargo test\\r"`));
  });

  test("F6: an older save's answer does not put older text in the notes being typed", async () => {
    fake.notesState[key("atlas")] = projectNotes("", null);
    const setNotes = fake.setNotes;
    const releases: (() => void)[] = [];
    let calls = 0;
    vi.spyOn(fake, "setNotes").mockImplementation(async (...args): Promise<ProjectNotes> => {
      calls++;
      await new Promise<void>((r) => releases.push(r));
      return setNotes(...args);
    });
    await atlas();
    fireEvent.click(within(head()).getByRole("button", { name: "Notes" }));
    const panel = await screen.findByRole("region", { name: "Notes for atlas" });
    const box = () => within(panel).getByRole("textbox", { name: "Notes" }) as HTMLTextAreaElement;
    fireEvent.change(box(), { target: { value: "abc" } });
    await waitFor(() => expect(calls).toBe(1), { timeout: 2000 });
    fireEvent.change(box(), { target: { value: "abcd" } });
    await waitFor(() => expect(calls).toBe(2), { timeout: 2000 });
    // The first, slow save answers while the second is on its way.
    act(() => releases[0]!());
    await waitFor(() => expect(useHive.getState().notes?.[key("atlas")]?.text).toBe("abc"));
    await new Promise((r) => setTimeout(r, 20));
    expect(box().value).toBe("abcd");
    act(() => releases[1]!());
    await waitFor(() => expect(useHive.getState().notes?.[key("atlas")]?.text).toBe("abcd"));
    expect(box().value).toBe("abcd");
  });

  /** Opens atlas's notes panel to edit, with its session in view; the session's id. */
  async function notesOpen(text: string, link: string | null) {
    fake.notesState[key("atlas")] = projectNotes(text, link);
    await atlas();
    const view = useHive.getState().view;
    const session = view.kind === "session" ? view.session : "";
    fireEvent.click(within(head()).getByRole("button", { name: "Notes" }));
    const panel = await screen.findByRole("region", { name: "Notes for atlas" });
    fireEvent.click(within(panel).getByRole("button", { name: "Edit" }));
    return { session, panel };
  }

  test("Deferred 1: an accepted notes proposal wins over typing not yet saved", async () => {
    const { session, panel } = await notesOpen("# Old", "https://wiki.hive.localhost/atlas");
    const box = () => within(panel).getByRole("textbox", { name: "Notes" }) as HTMLTextAreaElement;
    fireEvent.change(box(), { target: { value: "# Typing" } });
    act(() => void fake.live.propose(session, key("atlas"), { kind: "notes", before: "# Old", after: "# Accepted" }));
    fireEvent.click(within(await screen.findByRole("region", { name: "Change the project's notes?" })).getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(box().value).toBe("# Accepted"));
    // The typing is dropped, not saved over the proposal once its wait ends.
    await new Promise((r) => setTimeout(r, 800));
    expect(fake.notesState[key("atlas")]?.text).toBe("# Accepted");
    expect(box().value).toBe("# Accepted");
  });

  test("Deferred 1: an accepted link proposal wins over a link being typed, and leaves the notes' typing", async () => {
    const { session, panel } = await notesOpen("# Old", "https://wiki.hive.localhost/atlas");
    const field = () => within(panel).getByRole("textbox", { name: "Wiki page" }) as HTMLInputElement;
    const box = () => within(panel).getByRole("textbox", { name: "Notes" }) as HTMLTextAreaElement;
    fireEvent.change(field(), { target: { value: "https://wiki.hive.localhost/half" } });
    fireEvent.change(box(), { target: { value: "# Typing" } });
    act(() =>
      void fake.live.propose(session, key("atlas"), {
        kind: "link",
        before: "https://wiki.hive.localhost/atlas",
        after: "https://wiki.hive.localhost/new",
      }),
    );
    fireEvent.click(within(await screen.findByRole("region", { name: "Change the project's wiki link?" })).getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(field().value).toBe("https://wiki.hive.localhost/new"));
    expect(box().value).toBe("# Typing");
    await waitFor(() => expect(fake.notesState[key("atlas")]?.text).toBe("# Typing"));
    expect(fake.notesState[key("atlas")]?.link).toBe("https://wiki.hive.localhost/new");
  });

  test("F7: the list of your messages closes when the view moves, so Esc there is not taken", async () => {
    await atlas();
    await waitFor(() => expect(useHive.getState().messages["atlas-s0"]?.length ?? 0).toBeGreaterThan(0));
    fireEvent.click(within(screen.getByRole("group", { name: "Your messages" })).getByRole("button", { name: "List your messages" }));
    expect(useHive.getState().messagesOpen).toBe("atlas-s0");
    act(() => useHive.getState().back());
    await waitFor(() => expect(useHive.getState().view.kind).toBe("hive"));
    expect(useHive.getState().messagesOpen).toBeNull();
  });
});
