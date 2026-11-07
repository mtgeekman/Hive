// Phase 7b.7's items (decided 2026-10-28 and 2026-10-29): each describe names its item.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { StrictMode } from "react";
import { afterEach, beforeEach, describe, expect, onTestFinished, test, vi } from "vitest";
import { App } from "./App";
import { createFake, type Fake, projectNotes } from "./fake";
import { type ProjectNotes, RECENT_CALLS } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { forgetScreens, type Screen, setScreenMaker } from "./terminal/terminals";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const NOW = Date.now();

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: NOW });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("item 43: a session's proposal to change the project's notes, on a card", () => {
  const key = (name: string) => `E:\\dev\\${name}`;
  const head = () => screen.getByRole("heading", { level: 1 }).closest(".project-head") as HTMLElement;

  async function atlas() {
    fake.notesState[key("atlas")] = projectNotes("# Old", "https://wiki.hive.localhost/atlas");
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    const view = useHive.getState().view;
    return view.kind === "session" ? view.session : "";
  }

  test("the card shows the notes now beside the proposed, waits on the user, and Accept writes them", async () => {
    const session = await atlas();
    act(() => void fake.live.propose(session, key("atlas"), { kind: "notes", before: "# Old", after: "# New\n- probe done" }));
    const card = await screen.findByRole("region", { name: "Change the project's notes?" });
    expect(within(card).getByLabelText("Now").textContent).toBe("# Old");
    expect(within(card).getByLabelText("Proposed").textContent).toBe("# New\n- probe done");
    expect(screen.getAllByText("Needs you").length).toBeGreaterThan(0);
    fireEvent.click(within(card).getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(fake.calls).toContain(`answerProposal ${session} proposal-1 true`));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Change the project's notes?" })).toBeNull());
    expect(useHive.getState().notes?.[key("atlas")]).toEqual(
      projectNotes("# New\n- probe done", "https://wiki.hive.localhost/atlas"),
    );
  });

  test("Decline writes nothing, and Accept after the notes changed says nothing was written", async () => {
    const session = await atlas();
    act(() => void fake.live.propose(session, key("atlas"), { kind: "notes", before: "# Old", after: "# New" }));
    fireEvent.click(within(await screen.findByRole("region", { name: "Change the project's notes?" })).getByRole("button", { name: "Decline" }));
    await waitFor(() => expect(fake.calls).toContain(`answerProposal ${session} proposal-1 false`));
    expect(fake.notesState[key("atlas")]?.text).toBe("# Old");

    act(() => void fake.live.propose(session, key("atlas"), { kind: "notes", before: "# Old", after: "# New" }));
    const card = await screen.findByRole("region", { name: "Change the project's notes?" });
    // The user's own edit lands between the proposal and the Accept.
    fake.notesState[key("atlas")] = projectNotes("# Mine", null);
    fireEvent.click(within(card).getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(useHive.getState().error ?? "").toContain("nothing was written"));
    expect(fake.notesState[key("atlas")]?.text).toBe("# Mine");
  });

  test("a link proposal says when it removes the link", async () => {
    const session = await atlas();
    act(() => void fake.live.propose(session, key("atlas"), { kind: "link", before: "https://wiki.hive.localhost/atlas", after: null }));
    const card = await screen.findByRole("region", { name: "Remove the project's wiki link?" });
    expect(within(card).getByLabelText("Now").textContent).toBe("https://wiki.hive.localhost/atlas");
    expect(within(card).getByLabelText("Proposed").textContent).toBe("No link");
    fireEvent.click(within(card).getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(useHive.getState().notes?.[key("atlas")]).toEqual(projectNotes("# Old", null)));
  });

  test("an open notes panel shows an accepted change, unless typing waits to be saved", async () => {
    const session = await atlas();
    fireEvent.click(within(head()).getByRole("button", { name: "Notes" }));
    const panel = await screen.findByRole("region", { name: "Notes for atlas" });
    expect(within(panel).getByRole("heading", { name: "Old" })).toBeDefined();
    act(() => void fake.live.propose(session, key("atlas"), { kind: "notes", before: "# Old", after: "# Accepted" }));
    fireEvent.click(within(await screen.findByRole("region", { name: "Change the project's notes?" })).getByRole("button", { name: "Accept" }));
    expect(await within(panel).findByRole("heading", { name: "Accepted" })).toBeDefined();
    expect((within(panel).getByRole("textbox", { name: "Wiki page" }) as HTMLInputElement).value).toBe(
      "https://wiki.hive.localhost/atlas",
    );

    // Typing not yet saved is the user's newer word: an accepted change does not replace it.
    fireEvent.click(within(panel).getByRole("button", { name: "Edit" }));
    fireEvent.change(within(panel).getByRole("textbox", { name: "Notes" }), { target: { value: "# Typing" } });
    act(() => void fake.live.propose(session, key("atlas"), { kind: "link", before: "https://wiki.hive.localhost/atlas", after: "https://wiki.hive.localhost/new" }));
    fireEvent.click(within(await screen.findByRole("region", { name: "Change the project's wiki link?" })).getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(useHive.getState().notes?.[key("atlas")]?.link).toBe("https://wiki.hive.localhost/new"));
    expect((within(panel).getByRole("textbox", { name: "Notes" }) as HTMLTextAreaElement).value).toBe("# Typing");
    expect((within(panel).getByRole("textbox", { name: "Wiki page" }) as HTMLInputElement).value).toBe("https://wiki.hive.localhost/new");
  });
});

describe("item 44: the project's commands", () => {
  const key = (name: string) => `E:\\dev\\${name}`;
  const head = () => screen.getByRole("heading", { level: 1 }).closest(".project-head") as HTMLElement;
  const test1 = { name: "test", command: "cargo test --workspace", description: "All but the UI." };
  const starts = () => fake.calls.filter((c) => c.startsWith(`terminalStart ${key("atlas")}`));

  /** A screen in place of xterm's, which needs WebGL (as the Phase 7 terminal tests do). */
  class FakeScreen implements Screen {
    readonly element = document.createElement("div");
    readonly cols = 100;
    readonly rows = 20;
    show() {
      return true;
    }
    fit() {
      return false;
    }
    write(_data: Uint8Array | string, done?: () => void) {
      done?.();
    }
    onData() {}
    onKey() {}
    selection() {
      return "";
    }
    clearSelection() {}
    focus() {}
    refresh() {}
    dispose() {}
  }

  async function commandsOf(more: Partial<ProjectNotes> = {}) {
    forgetScreens();
    setScreenMaker(async () => new FakeScreen());
    fake.notesState[key("atlas")] = projectNotes("# Atlas", null, { commands: [test1], ...more });
    // In strict mode, as the app runs: its effects run twice, and a run starts one terminal.
    render(
      <StrictMode>
        <App />
      </StrictMode>,
    );
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    // Since 7b.8 (item 48) the commands have their own dialog, opened beside Notes.
    fireEvent.click(within(head()).getByRole("button", { name: "Commands" }));
    return screen.getByRole("dialog", { name: "Commands for atlas" });
  }

  test("each command shows its line, and its name unfolds what it is for", async () => {
    const panel = await commandsOf();
    const shown = within(panel).getByRole("group", { name: "Command test" });
    expect(within(shown).getByLabelText("Command line").textContent).toBe("cargo test --workspace");
    expect(within(shown).queryByText("All but the UI.")).toBeNull();
    fireEvent.click(within(panel).getByRole("button", { name: "test" }));
    expect(within(shown).getByText("All but the UI.")).toBeDefined();
    expect((within(panel).getByRole("checkbox", { name: "Run presses Enter" }) as HTMLInputElement).checked).toBe(true);
  });

  test("Copy puts the shown command's line on the clipboard and says so", async () => {
    const writeText = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    const panel = await commandsOf();
    const copy = within(panel).getByRole("button", { name: "Copy the command line" });
    expect(copy.textContent).toBe("Copy");
    fireEvent.click(copy);
    expect(writeText).toHaveBeenCalledWith("cargo test --workspace");
    await waitFor(() => expect(copy.textContent).toBe("Copied"));
  });

  test("the user adds, changes and removes a command, and a refused one says why", async () => {
    const panel = await commandsOf();
    fireEvent.click(within(panel).getByRole("button", { name: "Add command" }));
    let form = within(panel).getByRole("form", { name: "New command" });
    fireEvent.change(within(form).getByLabelText("Name"), { target: { value: " build " } });
    fireEvent.change(within(form).getByLabelText("Command line"), { target: { value: "cargo build --release" } });
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(fake.notesState[key("atlas")]?.commands.map((c) => c.name)).toEqual(["test", "build"]));
    expect(within(panel).getByRole("group", { name: "Command build" })).toBeDefined();

    fireEvent.click(within(panel).getByRole("button", { name: "More for build" }));
    fireEvent.click(within(panel).getByRole("menuitem", { name: "Edit" }));
    form = within(panel).getByRole("form", { name: "Edit build" });
    fireEvent.change(within(form).getByLabelText("Command line"), { target: { value: "cargo build" } });
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(fake.notesState[key("atlas")]?.commands[1]?.command).toBe("cargo build"));

    // A second command named test is refused, and the form stays to fix it.
    fireEvent.click(within(panel).getByRole("button", { name: "Add command" }));
    form = within(panel).getByRole("form", { name: "New command" });
    fireEvent.change(within(form).getByLabelText("Name"), { target: { value: "test" } });
    fireEvent.change(within(form).getByLabelText("Command line"), { target: { value: "x" } });
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    expect(await within(panel).findByText("there are two commands named test")).toBeDefined();
    fireEvent.click(within(form).getByRole("button", { name: "Cancel" }));

    fireEvent.click(within(panel).getByRole("button", { name: "More for test" }));
    fireEvent.click(within(panel).getByRole("menuitem", { name: "Remove" }));
    await waitFor(() => expect(fake.notesState[key("atlas")]?.commands.map((c) => c.name)).toEqual(["build"]));
    expect(fake.notesState[key("atlas")]?.text).toBe("# Atlas");
  });

  test("Run in terminal opens the dock, starts the terminal once, and types the line with Enter or not", async () => {
    const panel = await commandsOf();
    fireEvent.click(within(panel).getByRole("button", { name: "Run" }));
    // Run closes the dialog so the terminal shows.
    expect(screen.queryByRole("dialog", { name: "Commands for atlas" })).toBeNull();
    await waitFor(() => expect(fake.calls).toContain(`terminalWrite ${key("atlas")} "cargo test --workspace\\r"`));
    expect(useHive.getState().dockOpen).toBe(true);
    expect(starts()).toHaveLength(1);

    // Enter off for the project: the line is typed and left for the user to run.
    fireEvent.click(within(head()).getByRole("button", { name: "Commands" }));
    const again = screen.getByRole("dialog", { name: "Commands for atlas" });
    fireEvent.click(within(again).getByRole("checkbox", { name: "Run presses Enter" }));
    await waitFor(() => expect(fake.notesState[key("atlas")]?.pressEnter).toBe(false));
    fireEvent.click(within(again).getByRole("button", { name: "Run" }));
    await waitFor(() => expect(fake.calls).toContain(`terminalWrite ${key("atlas")} "cargo test --workspace"`));
    // Through core's Run, which clears a line left at the prompt first (item 152).
    expect(fake.calls).toContain(`terminalRun ${key("atlas")} "cargo test --workspace"`);
    expect(starts()).toHaveLength(1);

    // The dock shown again (to the hive and back) neither starts the shell nor types the run again.
    const writes = () => fake.calls.filter((c) => c.startsWith(`terminalWrite ${key("atlas")}`)).length;
    const typed = writes();
    act(() => useHive.getState().back());
    await waitFor(() => expect(useHive.getState().view.kind).toBe("hive"));
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    await new Promise((r) => setTimeout(r, 100));
    expect(writes()).toBe(typed);
    expect(starts()).toHaveLength(1);
  });

  /** A side of a command card, as its labels and values in order. */
  const fields = (side: HTMLElement) => Array.from(side.querySelectorAll("dt, dd"), (n) => n.textContent);

  test("a session's command proposal shows its name, line and what it is for, each labelled, and Accept keeps it", async () => {
    await commandsOf();
    const view = useHive.getState().view;
    const session = view.kind === "session" ? view.session : "";
    const build = { name: "build", command: "cargo build --release", description: "The release app." };
    act(() => void fake.live.propose(session, key("atlas"), { kind: "command", name: "build", before: null, after: build }));
    const card = await screen.findByRole("region", { name: "Add the command build?" });
    expect(within(card).getByLabelText("Now").textContent).toBe("No such command");
    expect(fields(within(card).getByLabelText("Proposed"))).toEqual([
      "Name",
      "build",
      "Command",
      "cargo build --release",
      "Description",
      "The release app.",
    ]);
    fireEvent.click(within(card).getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(useHive.getState().notes?.[key("atlas")]?.commands).toEqual([test1, build]));
    act(() => void fake.live.propose(session, key("atlas"), { kind: "command", name: "test", before: test1, after: null }));
    const remove = await screen.findByRole("region", { name: "Remove the command test?" });
    expect(fields(within(remove).getByLabelText("Now"))).toEqual([
      "Name",
      "test",
      "Command",
      "cargo test --workspace",
      "Description",
      "All but the UI.",
    ]);
    expect(within(remove).getByLabelText("Proposed").textContent).toBe("No such command");
  });
});

describe("items 39 and 40: the right panel folds, and each of its sections, kept per project", () => {
  const key = (name: string) => `E:\\dev\\${name}`;
  const panel = () => screen.getByRole("complementary", { name: "This session" });
  const heading = (name: string) => within(panel()).queryByRole("heading", { name });

  async function chat(project: string) {
    fireEvent.click(await findTile(project));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ kind: "session", project: key(project) }));
  }

  async function home() {
    act(() => useHive.getState().back());
    await waitFor(() => expect(useHive.getState().view.kind).toBe("hive"));
  }

  test("the pane folds to its edge and back, each project keeping its own", async () => {
    render(<App />);
    await chat("atlas");
    expect(heading("Side jobs")).not.toBeNull();
    fireEvent.click(within(panel()).getByRole("button", { name: "Fold the right panel" }));
    await waitFor(() => expect(heading("Side jobs")).toBeNull());
    expect(fake.calls).toContain(`setFolded ${key("atlas")} panel true`);
    expect(fake.settingsState.folded).toEqual({ [key("atlas")]: ["panel"] });

    await home();
    await chat("beacon");
    expect(heading("Side jobs")).not.toBeNull();
    await home();
    await chat("atlas");
    expect(heading("Side jobs")).toBeNull();
    fireEvent.click(within(panel()).getByRole("button", { name: "Show the right panel" }));
    await waitFor(() => expect(heading("Side jobs")).not.toBeNull());
    expect(fake.settingsState.folded).toEqual({});
  });

  test("a section folds from its header, and the next run opens the panel as it was left", async () => {
    fake.settingsState = { ...fake.settingsState, folded: { [key("atlas")]: ["files"] } };
    render(<App />);
    await chat("atlas");
    const files = within(panel()).getByRole("button", { name: "Changed files" });
    expect(files.getAttribute("aria-expanded")).toBe("false");
    expect(within(panel()).queryByRole("button", { name: /: see its edits$/ })).toBeNull();
    expect(within(panel()).getByRole("button", { name: "Tool calls as a table" })).toBeDefined();

    fireEvent.click(within(panel()).getByRole("button", { name: "Tool calls" }));
    await waitFor(() => expect(within(panel()).queryByRole("button", { name: "Tool calls as a table" })).toBeNull());
    expect(within(panel()).getByRole("button", { name: "Tool calls" }).getAttribute("aria-expanded")).toBe("false");
    expect(fake.settingsState.folded).toEqual({ [key("atlas")]: ["calls", "files"] });
    fireEvent.click(files);
    await waitFor(() => expect(fake.settingsState.folded).toEqual({ [key("atlas")]: ["calls"] }));
  });
});

describe("item 42: Compact beside the Context row", () => {
  test("sends /compact as a message, only while the session's process runs and no turn does", async () => {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    const panel = await screen.findByRole("complementary", { name: "This session" });
    const compact = () => within(panel).getByRole("button", { name: "Compact" }) as HTMLButtonElement;
    expect(compact().disabled).toBe(true);
    act(() => void fake.live.warm({ session: "atlas-s0", cwd: "E:\\dev\\atlas", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
    await waitFor(() => expect(compact().disabled).toBe(false));
    fireEvent.click(compact());
    await waitFor(() => expect(fake.calls).toContain("send atlas-s0 resume /compact"));
    // The turn it started runs: no second compaction meanwhile.
    await waitFor(() => expect(compact().disabled).toBe(true));
  });
});

describe("item 41: the tool calls section lists the newest calls", () => {
  test("the newest ten, newest first, each opening in the inspector, with the table and timeline kept", async () => {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    const panel = await screen.findByRole("complementary", { name: "This session" });
    const list = await within(panel).findByRole("list", { name: "Newest tool calls" });
    const view = useHive.getState().view;
    const session = view.kind === "session" ? view.session : "";
    const every = await fake.toolCalls(session);
    const newest = every.slice(-RECENT_CALLS).reverse();
    expect(every.length).toBeGreaterThan(RECENT_CALLS);
    const rows = within(list).getAllByRole("button");
    expect(rows.map((r) => r.getAttribute("aria-label"))).toEqual(
      newest.map((c) => `Open ${c.name}${c.subject ? ` ${c.subject}` : ""} in the inspector`),
    );
    fireEvent.click(rows[0]!);
    await waitFor(() => expect(useHive.getState().sheet).toMatchObject({ kind: "call", call: newest[0]!.id }));
    expect(screen.getByRole("region", { name: /^Tool call / })).toBeDefined();
    expect(within(panel).getByRole("button", { name: "Tool calls as a table" })).toBeDefined();
    expect(within(panel).getByRole("button", { name: "Tool calls on a timeline" })).toBeDefined();
  });
});

describe("item 45: Up, List and Down through your messages", () => {
  const group = () => screen.getByRole("group", { name: "Your messages" });
  const button = (name: string) => within(group()).getByRole("button", { name }) as HTMLButtonElement;

  /** The jumps asked, newest last: the transcript takes each as soon as its row is there. */
  let jumps: { session: string; item: string }[] = [];
  const jumped = () => jumps.at(-1);

  /** Opens atlas's session and waits for its messages from core. */
  async function atlasMessages() {
    jumps = [];
    const unsubscribe = useHive.subscribe((s, before) => {
      if (s.jump && s.jump !== before.jump) jumps.push(s.jump);
    });
    onTestFinished(unsubscribe);
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().messages["atlas-s0"]?.length ?? 0).toBeGreaterThan(2));
    return useHive.getState().messages["atlas-s0"]!;
  }

  test("List shows every message of yours, the newest last, and picking one jumps to it", async () => {
    const messages = await atlasMessages();
    expect(messages.every((m) => !m.line.startsWith("/"))).toBe(true);
    fireEvent.click(button("List your messages"));
    const list = screen.getByRole("dialog", { name: "Your messages in this session" });
    const rows = within(list).getAllByRole("button");
    expect(rows).toHaveLength(messages.length);
    expect(rows.at(-1)!.textContent).toContain(messages.at(-1)!.line);
    expect(button("List your messages").getAttribute("aria-expanded")).toBe("true");
    // The oldest is far above the rows loaded: its page is loaded, then its row is jumped to.
    fireEvent.click(rows[0]!);
    await waitFor(() => expect(jumped()).toMatchObject({ session: "atlas-s0", item: messages[0]!.item }));
    expect(useHive.getState().messagesOpen).toBeNull();
    expect(fake.calls.some((c) => c.startsWith("backTo atlas-s0"))).toBe(true);
    const items = useHive.getState().sessions["atlas-s0"]!.items;
    expect(items.some((i) => i.id === messages[0]!.item)).toBe(true);
  });

  test("Up and Down step from the row at the top of the view, and go grey with nothing that way", async () => {
    const messages = await atlasMessages();
    // No top known yet (the view at its end): Up goes to the newest; nothing is below.
    expect(button("Your next message").disabled).toBe(true);
    fireEvent.click(button("Your previous message"));
    await waitFor(() => expect(jumped()?.item).toBe(messages.at(-1)!.item));

    const middle = messages[Math.floor(messages.length / 2)]!;
    act(() => useHive.getState().setTop("atlas-s0", middle.pos));
    const at = messages.indexOf(middle);
    fireEvent.click(button("Your previous message"));
    await waitFor(() => expect(jumped()?.item).toBe(messages[at - 1]!.item));
    fireEvent.click(button("Your next message"));
    await waitFor(() => expect(jumped()?.item).toBe(messages[at + 1]!.item));

    act(() => useHive.getState().setTop("atlas-s0", messages[0]!.pos));
    expect(button("Your previous message").disabled).toBe(true);
    expect(button("Your next message").disabled).toBe(false);
  });

  test("Esc closes the list before the search bar, and a press elsewhere closes it too", async () => {
    await atlasMessages();
    act(() => useHive.getState().openSearch("atlas-s0"));
    fireEvent.click(button("List your messages"));
    expect(screen.getByRole("dialog", { name: "Your messages in this session" })).toBeDefined();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("dialog", { name: "Your messages in this session" })).toBeNull();
    expect(useHive.getState().search).not.toBeNull();

    fireEvent.click(button("List your messages"));
    fireEvent.pointerDown(document.body);
    expect(screen.queryByRole("dialog", { name: "Your messages in this session" })).toBeNull();
  });
});
