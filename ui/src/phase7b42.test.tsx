// Phase 7b.42, fixes from two outside reviews: each test names the plan's item it pins
// (plans/plan-outside-review-fixes).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { ChatHandoffDialog } from "./chat/ChatHandoff";
import { codeModeResume } from "./chat/ChatView";
import { SourceFile } from "./chat/FilePane";
import { runsIn } from "./chat/ItemRow";
import { Markdown } from "./chat/Markdown";
import { forgetAgentsAway } from "./chrome/Agents";
import { forgetAway } from "./chrome/ClaudeMd";
import { forgetSkillsAway } from "./chrome/Skills";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { previewAddress, previewCovered, useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("item 3: a staged rename in the git pane", () => {
  const pane = () => screen.getByRole("complementary", { name: "Git" });
  /** cinder's git pane, with `src/old.rs` renamed to `src/new.rs` and staged. */
  async function opened() {
    fake.git.status!.staged = [{ path: "src/new.rs", oldPath: "src/old.rs", kind: "R", added: 0, removed: 0 }];
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    fireEvent.click(screen.getByRole("button", { name: "Git" }));
    await within(pane()).findByRole("button", { name: "main" });
  }
  const acts = () => fake.calls.filter((c) => c.startsWith("gitAct"));

  test("its row unstages both of its paths", async () => {
    await opened();
    fireEvent.click(within(pane()).getByRole("button", { name: "Unstage new.rs" }));
    await waitFor(() => expect(acts()).toEqual(["gitAct unstage src/old.rs,src/new.rs"]));
  });

  test("its diff is asked for with both paths, and unstages both", async () => {
    await opened();
    fireEvent.click(within(pane()).getByRole("button", { name: "src/new.rs: see its diff" }));
    await waitFor(() => expect(fake.calls).toContain("gitDiff src/new.rs true false from src/old.rs"));
    fireEvent.click(await within(pane()).findByRole("button", { name: "Unstage file" }));
    await waitFor(() => expect(acts()).toEqual(["gitAct unstage src/old.rs,src/new.rs"]));
  });

  test("review finding 2: a staged copy goes by its own path, leaving the file it was copied from", async () => {
    fake.git.status!.staged = [{ path: "src/copy.rs", oldPath: "src/old.rs", kind: "C", added: 0, removed: 0 }];
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    fireEvent.click(screen.getByRole("button", { name: "Git" }));
    await within(pane()).findByRole("button", { name: "main" });
    fireEvent.click(within(pane()).getByRole("button", { name: "src/copy.rs: see its diff" }));
    await waitFor(() => expect(fake.calls).toContain("gitDiff src/copy.rs true false"));
    fireEvent.click(await within(pane()).findByRole("button", { name: "Unstage file" }));
    await waitFor(() => expect(acts()).toEqual(["gitAct unstage src/copy.rs"]));
  });

  test("a file that was not renamed goes by its one path, as before", async () => {
    await opened();
    fireEvent.click(within(pane()).getByRole("button", { name: "ui/src/chat/LiveRows.tsx: see its diff" }));
    await waitFor(() => expect(fake.calls).toContain("gitDiff ui/src/chat/LiveRows.tsx false false"));
    fireEvent.click(await within(pane()).findByRole("button", { name: "Stage file" }));
    await waitFor(() => expect(acts()).toEqual(["gitAct stage ui/src/chat/LiveRows.tsx"]));
  });
});

describe("item 4: a card's answers go by a question's id where it has one", () => {
  const option = (label: string) => ({ label, description: null, preview: null });
  const asks = (id: string | null, header: string) => ({ id, question: "Which color?", header, options: [option("Red"), option("Blue")], multiSelect: false });

  /** cinder's newest session with a card asking `questions`. */
  async function card(questions: ReturnType<typeof asks>[]) {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    act(() => void fake.live.askQuestions("cinder-s0", questions));
    return screen.findByRole("region", { name: "Claude asks you" });
  }
  const answered = () => fake.calls.filter((c) => c.startsWith("answer"));

  test("two questions of the same words each send their own answer", async () => {
    const c = await card([asks("fg", "Text"), asks("bg", "Page")]);
    const [red] = within(c).getAllByRole("radio", { name: /Red/ });
    const [, blue] = within(c).getAllByRole("radio", { name: /Blue/ });
    fireEvent.click(red!);
    fireEvent.click(blue!);
    fireEvent.click(within(c).getByRole("button", { name: "Submit" }));
    await waitFor(() => expect(answered()).toEqual([`answer cinder-s0 req-1 answers {"fg":"Red","bg":"Blue"}`]));
  });

  test("a question with no id is answered by its text, as before", async () => {
    const c = await card([asks(null, "Text")]);
    fireEvent.click(within(c).getByRole("radio", { name: /Blue/ }));
    fireEvent.click(within(c).getByRole("button", { name: "Submit" }));
    await waitFor(() => expect(answered()).toEqual([`answer cinder-s0 req-1 answers {"Which color?":"Blue"}`]));
  });
});

describe("items 5 and 6: a chat's handoff dialog", () => {
  const asked = { action: "notes" as const, from: "chat-1", text: "Keep this", project: "cinder" };

  test("item 5: the preview's page hides under it", () => {
    const s = useHive.getState();
    expect(previewCovered(s)).toBe(false);
    expect(previewCovered({ ...s, chatHandoff: { ...asked, project: null } })).toBe(true);
    expect(previewCovered({ ...s, chatHandoff: asked })).toBe(true);
  });

  test("item 6: notes that could not be read say so, and nothing can be saved over them", () => {
    act(() => useHive.setState({ chatHandoff: asked, notes: null, notesFailed: "the file is locked" }));
    render(<ChatHandoffDialog />);
    expect(screen.getByRole("alert").textContent).toBe("Hive could not read the notes: the file is locked");
    expect(screen.queryByText("Reading the notes...")).toBeNull();
    expect((screen.getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(true);
  });

  test("item 6: notes still being read say that, as before", () => {
    act(() => useHive.setState({ chatHandoff: asked, notes: null, notesFailed: null }));
    render(<ChatHandoffDialog />);
    expect(screen.getByText("Reading the notes...")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

describe("item 8: a reply's shell blocks run in a project's terminal, and a chat has none", () => {
  test("a project's session names its project, and a chat's names none", async () => {
    const overview = await fake.overview();
    const project = overview.tiles[0]!.key;
    expect(runsIn({ overview, view: { kind: "session", project, session: "s" } })).toBe(project);
    expect(runsIn({ overview, view: { kind: "session", project: overview.chat.folder, session: "s" } })).toBeNull();
    expect(runsIn({ overview, view: { kind: "hive" } })).toBeNull();
  });

  test("with no project to run in, a shell block has no Run button", () => {
    const text = "```sh\ngit status\n```\n";
    const drawn = render(<Markdown text={text} runIn={null} />);
    const runs = () => screen.queryAllByRole("button", { name: /^(Run all|Type in the terminal)/ });
    expect(runs()).toEqual([]);
    drawn.unmount();
    render(<Markdown text={text} runIn="E:/dev/atlas" />);
    expect(runs().length).toBeGreaterThan(0);
  });
});

describe("item 11: Ctrl+Z in the Agents pane", () => {
  beforeEach(() => {
    forgetAway();
    forgetSkillsAway();
    forgetAgentsAway();
  });

  /** cinder's Agents pane, with the reviewer agent edited to `text`. */
  async function edited(text: string) {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByRole("region", { name: "Conversation" });
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    fireEvent.click(await screen.findByRole("tab", { name: "Agents" }));
    const pane = await screen.findByRole("region", { name: /^Agents for / });
    fireEvent.click(await within(pane).findByRole("button", { name: "reviewer" }));
    await within(pane).findByText("Review the diff closely.");
    fireEvent.click(within(pane).getByRole("button", { name: "Edit" }));
    fireEvent.change(within(pane).getByRole("textbox", { name: "The agent reviewer" }), { target: { value: text } });
    return pane;
  }
  const box = (pane: HTMLElement) => within(pane).getByRole("textbox", { name: "The agent reviewer" }) as HTMLTextAreaElement;

  test("in the New agent name box it is the box's own, and the open agent's text stays", async () => {
    const pane = await edited("Typed.");
    fireEvent.click(within(pane).getByRole("button", { name: "New agent" }));
    const name = within(within(pane).getByRole("form", { name: "New agent" })).getByRole("textbox", { name: "Name" });
    // Not prevented: the browser's own undo of the box's text goes ahead.
    expect(fireEvent.keyDown(name, { key: "z", ctrlKey: true })).toBe(true);
    expect(box(pane).value).toBe("Typed.");
  });

  test("in the agent's own text it undoes the edit, as before", async () => {
    const pane = await edited("Typed.");
    expect(fireEvent.keyDown(box(pane), { key: "z", ctrlKey: true })).toBe(false);
    await waitFor(() => expect(box(pane).value).not.toBe("Typed."));
  });
});

describe("item 16: a link to a file on a network share", () => {
  const SHARE = "\\\\files.example\\share\\report.html";
  const inSession = () => act(() => useHive.setState({ view: { kind: "session", project: "E:/dev/atlas", session: "s" } }));

  test("is not offered the preview, which would connect to its server on a click", () => {
    inSession();
    const { canPreview } = useHive.getState();
    expect(canPreview(SHARE)).toBe(false);
    expect(canPreview("file://files.example/share/report.html")).toBe(false);
  });

  test("a web page and a file on this machine's drives are offered it, as before", () => {
    inSession();
    const { canPreview } = useHive.getState();
    expect(canPreview("http://localhost:5173/a")).toBe(true);
    expect(canPreview("C:/pages/a.html")).toBe(true);
    expect(canPreview("file:///C:/pages/a.html")).toBe(true);
  });

  test("the address bar still takes a share's path the user types", () => {
    expect(previewAddress(SHARE)).toBe("file://files.example/share/report.html");
  });

  test("review finding 5: a file address naming no server and no drive is no address, as core has it", () => {
    inSession();
    for (const odd of ["file:////files.example/share/report.html", "file:///Windows/win.ini", "file:///c$/Windows/win.ini"]) {
      expect(previewAddress(odd), odd).toBeNull();
      expect(useHive.getState().canPreview(odd), odd).toBe(false);
    }
    expect(previewAddress("file:///C:/pages/a.html")).toBe("file:///C:/pages/a.html");
    expect(previewAddress("file://localhost/C:/pages/a.html")).toBe("file:///C:/pages/a.html");
    expect(previewAddress("C:\\pages\\a.html")).toBe("file:///C:/pages/a.html");
  });
});

describe("item 18: the line that resumes a Code Mode session in the terminal", () => {
  test("is made for a plain session id, as before", () => {
    expect(codeModeResume("s-1")).toBe('$env:CLAUDE_CODE_EXPERIMENTAL_CODE_MODE = "1"; claude --resume s-1');
    expect(codeModeResume("0b3c9a52-7f1e-4c1d-9a55-2d4f1c7e9b10")).toContain("--resume 0b3c9a52-7f1e-4c1d-9a55-2d4f1c7e9b10");
  });

  test("is not made for an id the shell would read as more than a name", () => {
    // A session's id is its transcript's file name, which anything may have written.
    for (const id of ["a; calc", "a b", "$(calc)", "a`calc`", "a|b", "a&b", "-p", "", "a'b", 'a"b', "a\nb"]) {
      expect(codeModeResume(id), JSON.stringify(id)).toBeNull();
    }
  });
});

describe("7b.43: the Hive view's keys under a dialog", () => {
  const world = () => document.querySelector<HTMLElement>(".world")!.style.transform;

  test("Ctrl + = zooms the hive, and not while a dialog is open over it", async () => {
    render(<App />);
    const tile = await findTile("cinder");
    const before = world();
    // A dialog over the view: the key is the dialog's, not the hive's.
    act(() => useHive.setState({ projectDialog: { kind: "rename", key: tile.dataset.key ?? "cinder" } }));
    fireEvent.keyDown(window, { key: "=", ctrlKey: true });
    expect(world()).toBe(before);
    act(() => useHive.setState({ projectDialog: null }));
    // With nothing over it, the key zooms as before.
    fireEvent.keyDown(window, { key: "=", ctrlKey: true });
    await waitFor(() => expect(world()).not.toBe(before));
  });
});

describe("7b.43: Esc in the palette", () => {
  const palette = () => screen.queryByRole("dialog", { name: "Jump to a project or session" });

  test("closes it when the focus has left its input", async () => {
    render(<App />);
    await findTile("cinder");
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    await waitFor(() => expect(palette()).not.toBeNull());
    // The focus is elsewhere in the dialog (a Tab, a press on its edge): the key reaches no input.
    (document.activeElement as HTMLElement | null)?.blur();
    fireEvent.keyDown(document.body, { key: "Escape" });
    await waitFor(() => expect(palette()).toBeNull());
  });

  test("closes it from its input too, as before, and once", async () => {
    render(<App />);
    await findTile("cinder");
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    await waitFor(() => expect(palette()).not.toBeNull());
    fireEvent.keyDown(screen.getByRole("textbox", { name: "Search projects and sessions" }), { key: "Escape" });
    await waitFor(() => expect(palette()).toBeNull());
    expect(useHive.getState().view.kind).toBe("hive");
  });
});

describe("item 2: the file editor while a save is pending", () => {
  const ROOT = "E:/dev/atlas";

  test("text typed after Save is kept, and its own save starts from the saved file", async () => {
    fake.readFile = async () => ({ text: "first", fullLen: 5, binary: false, version: "v1" });
    const versions: string[] = [];
    let finish = () => {};
    fake.saveFile = (_root, _path, text, version) => {
      versions.push(version);
      return new Promise((done) => {
        finish = () => done({ text, fullLen: text.length, binary: false, version: `v${versions.length + 1}` });
      });
    };
    render(<SourceFile root={ROOT} path="pending.txt" />);
    fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
    const box = () => screen.getByRole("textbox", { name: "Edit pending.txt" }) as HTMLTextAreaElement;
    fireEvent.change(box(), { target: { value: "one" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    fireEvent.change(box(), { target: { value: "one two" } });
    await act(async () => finish());
    expect(box().value).toBe("one two");
    await waitFor(() => expect((screen.getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await act(async () => finish());
    expect(versions).toEqual(["v1", "v2"]);
    // Nothing more was typed, so that save ends the edit.
    await waitFor(() => expect(screen.queryByRole("textbox", { name: "Edit pending.txt" })).toBeNull());
  });

  test("review finding 8: an edit begun again from the old text is not passed off as made on the saved file", async () => {
    fake.readFile = async () => ({ text: "A", fullLen: 1, binary: false, version: "v1" });
    const versions: string[] = [];
    let finish = () => {};
    fake.saveFile = (_root, _path, text, version) => {
      versions.push(version);
      return new Promise((done) => {
        finish = () => done({ text, fullLen: text.length, binary: false, version: "v2" });
      });
    };
    render(<SourceFile root={ROOT} path="again.txt" />);
    const box = () => screen.getByRole("textbox", { name: "Edit again.txt" }) as HTMLTextAreaElement;
    fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
    fireEvent.change(box(), { target: { value: "B" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    // The save is still on its way: the edit is given up, and another begun on the old text.
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    expect(box().value).toBe("A");
    fireEvent.change(box(), { target: { value: "A2" } });
    await act(async () => finish());
    expect(box().value).toBe("A2");
    await waitFor(() => expect((screen.getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    // It still says the version it began on, so core refuses it as made on a file since changed.
    expect(versions).toEqual(["v1", "v1"]);
  });

  test("a save with nothing typed after it ends the edit, as before", async () => {
    fake.readFile = async () => ({ text: "first", fullLen: 5, binary: false, version: "v1" });
    fake.saveFile = async (_root, _path, text) => ({ text, fullLen: text.length, binary: false, version: "v2" });
    render(<SourceFile root={ROOT} path="plain.txt" />);
    fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
    fireEvent.change(screen.getByRole("textbox", { name: "Edit plain.txt" }), { target: { value: "second" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(screen.queryByRole("textbox", { name: "Edit plain.txt" })).toBeNull());
    expect(screen.getByRole("button", { name: "Edit" })).toBeTruthy();
  });
});
