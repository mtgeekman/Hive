// Phase 7b.16. Item 150: a site card about a page already open says what allowing it reaches.
// Item 152: Run on a reply's code block.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { FilePane, SourceFile } from "./chat/FilePane";
import { aboutTokens, ClaudeMdDialog, ClaudeMdPane, difference, editorState, forgetAway } from "./chrome/ClaudeMd";
import { HISTORY_MAX, historyKey, NO_HISTORY, recorded, redone, TYPING_GAP_MS, undone } from "./chrome/editHistory";
import { Spend } from "./chrome/Spend";
import { Usage } from "./chrome/Usage";
import { goalNotice, goalNow, goalParts, goalText } from "./chrome/usageGoal";
import { Inspector } from "./chat/Inspector";
import { ProposalRow, SiteRow } from "./chat/LiveRows";
import { Markdown } from "./chat/Markdown";
import { blockRuns, hasUnseen, isShellBlock, lineRuns, linesOf } from "./chat/runLines";
import { ShellCommand } from "./chat/Sheet";
import { FILE_PANE_HEIGHT_DEFAULT } from "./generated/core";
import type { EditorState, LiveState, Preview, ProjectSpend, ProposalCard, SessionSpend, SiteCard, ToolCall, UsageGoal, UsageWindow } from "./generated/core";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { previewCovered, useHive } from "./store";

const PROJECT = "E:\\p";
const fence = (language: string, body: string) => "```" + language + "\n" + body + "\n```\n";
const show = (text: string, runIn: string | null = PROJECT) => render(<Markdown text={text} runIn={runIn} />);
const lineButtons = () => screen.queryAllByRole("button", { name: /^Type in the terminal/ });

afterEach(() => {
  cleanup();
  forgetAway();
});

beforeEach(() => {
  act(() => useHive.setState({ terminalRun: null, dockOpen: false }));
});

describe("Run on a reply's code block (item 152)", () => {
  test("a line's Run types it with no Enter, whatever is around it", () => {
    show(fence("powershell", "  cargo test  \ncargo build"));
    fireEvent.click(screen.getByRole("button", { name: "Type in the terminal: cargo test" }));
    const run = useHive.getState().terminalRun;
    expect(run?.project).toBe(PROJECT);
    expect(run?.data).toBe("cargo test");
    expect(useHive.getState().dockOpen).toBe(true);
  });

  test("a comment and a blank line get no Run, and the others keep their place", () => {
    show(fence("bash", "# build it\ncargo build\n\ncargo test"));
    expect(lineButtons().map((b) => b.getAttribute("aria-label"))).toEqual([
      "Type in the terminal: cargo build",
      "Type in the terminal: cargo test",
    ]);
    expect(document.querySelectorAll(".code-run-none")).toHaveLength(2);
  });

  test("neither a block with no label whose lines are no known commands (items 186, 232) nor code in a language has it", () => {
    act(() => useHive.setState({ programs: new Set() }));
    const { unmount } = show(fence("", "cargo test"));
    expect(lineButtons()).toHaveLength(0);
    unmount();
    show(fence("rust", "fn main() {}"));
    expect(lineButtons()).toHaveLength(0);
    expect(screen.queryByRole("button", { name: "Run all" })).toBeNull();
    expect(screen.getByRole("button", { name: /Copy/ })).toBeTruthy();
  });

  test("text with no project to run in has no Run: another Markdown, or a reply being written", () => {
    show(fence("bash", "cargo test\ncargo build"), null);
    expect(lineButtons()).toHaveLength(0);
    expect(screen.queryByRole("button", { name: "Run all" })).toBeNull();
  });

  test("a line holding what the eye cannot check has no Run, and the block no Run all", () => {
    const hidden = "cargo test" + String.fromCodePoint(0x200b) + " --all";
    show(fence("bash", `cargo build\n${hidden}\ncargo run`));
    expect(lineButtons()).toHaveLength(2);
    expect(screen.queryByRole("button", { name: "Run all" })).toBeNull();
  });

  test("one line needs no Run all", () => {
    show(fence("bash", "# just this\ncargo test"));
    expect(screen.queryByRole("button", { name: "Run all" })).toBeNull();
  });

  test("Run all asks first, lists exactly the lines, and only its answer types them", () => {
    show(fence("bash", "# build\ncargo build\n\ncargo test"));
    fireEvent.click(screen.getByRole("button", { name: "Run all" }));
    expect(useHive.getState().terminalRun).toBeNull();
    const ask = within(screen.getByRole("group", { name: "Run every line" }));
    expect(ask.getByText(/cargo build/).textContent).toBe("# build\ncargo build\n\ncargo test");
    fireEvent.click(ask.getByRole("button", { name: "Run 4 lines" }));
    // Each line break is an Enter, and the last line has its own.
    expect(useHive.getState().terminalRun?.data).toBe("# build\rcargo build\r\rcargo test\r");
    expect(screen.queryByRole("group", { name: "Run every line" })).toBeNull();
  });

  test("Cancel types nothing", () => {
    show(fence("bash", "cargo build\ncargo test"));
    fireEvent.click(screen.getByRole("button", { name: "Run all" }));
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(useHive.getState().terminalRun).toBeNull();
    expect(screen.queryByRole("group", { name: "Run every line" })).toBeNull();
  });
});

describe("what a Run may type (item 152)", () => {
  test("the shell labels, and not no label (item 186)", () => {
    for (const label of ["bash", "sh", "powershell", "pwsh", "ps1", "cmd"]) expect(isShellBlock(label)).toBe(true);
    for (const label of ["console", "rust", "json", "text", null]) expect(isShellBlock(label)).toBe(false);
  });

  test("the characters core's check_command refuses, as its tests list them", () => {
    for (const code of [
      0x09, 0x1b, 0x15, 0x03, 0x7f, 0x85, 0x200b, 0x200e, 0x202e, 0x2066, 0x2069, 0xfeff, 0xad, 0x61c, 0x180e, 0x206a, 0xfff9,
      0x600, 0x110bd, 0x1d173, 0xe0001, 0xe0041, 0xe007f, 0x2028, 0x2029, 0xe0100, 0xe01ef, 0xfe00, 0xfe0d, 0x34f, 0x115f,
      0x1160, 0x3164, 0xffa0, 0x17b4, 0x180b, 0x2065, 0xfff0, 0xe0000, 0xe0fff,
    ]) {
      expect(hasUnseen(`a${String.fromCodePoint(code)}b`), code.toString(16)).toBe(true);
    }
  });

  test("an emoji's selector after a character shown passes; one alone or in a run does not", () => {
    const selector = String.fromCodePoint(0xfe0f);
    expect(hasUnseen(`a${selector}`)).toBe(false);
    expect(hasUnseen(selector)).toBe(true);
    expect(hasUnseen(`a${selector}${selector}`)).toBe(true);
  });

  test("ordinary command text passes, non-Latin letters and paths included", () => {
    for (const line of ['echo "ok" | Select-String -Pattern "a\\d"', "cd E:\\Development\\Hive", "echo héllo 世界"]) {
      expect(hasUnseen(line), line).toBe(false);
      expect(lineRuns(line), line).toBe(true);
    }
  });

  test("the block's blank end is left out, and a blank line within it kept", () => {
    expect(linesOf("a\r\n\r\nb\n\n  \n")).toEqual(["a", "", "b"]);
  });

  test("Run all counts lines that would run, and every line must be seen", () => {
    expect(blockRuns(["# one", "a"])).toBe(false);
    expect(blockRuns(["a", "", "b"])).toBe(true);
    expect(blockRuns(["a", "b", `# ${String.fromCodePoint(0x200b)}`])).toBe(false);
  });
});

const card = (onPage: boolean): SiteCard => ({
  requestId: "r1",
  host: "example.localhost",
  url: "http://example.localhost/settings",
  sinceMs: 0,
  onPage,
});

describe("a site card (item 150)", () => {
  test("about a page already open, it asks to read and use it and warns what that reaches", () => {
    render(<SiteRow session="s" card={card(true)} />);
    const row = screen.getByRole("region", { name: "Let this session read and use example.localhost?" });
    expect(row.textContent).toContain("http://example.localhost/settings");
    expect(row.textContent).toContain("signed in as you are");
    expect(row.textContent).toContain("every page of example.localhost");
    expect(screen.getByRole("button", { name: "Allow example.localhost" })).toBeTruthy();
  });

  test("about a page to open, it says what it always did", () => {
    render(<SiteRow session="s" card={card(false)} />);
    const row = screen.getByRole("region", { name: "Open example.localhost in the preview?" });
    expect(row.textContent).toContain("asked to open a page");
    expect(row.textContent).not.toContain("signed in");
  });
});

describe("a shell's sheet and a running call (items 155 and 156)", () => {
  const CALL = "toolu_a";
  let fake: Fake;
  const LONG = "$env:PATH = 'a;b;c'\ncargo test --workspace --no-fail-fast";
  const inputOf = (input: unknown): Preview => {
    const text = JSON.stringify(input);
    return { text, fullLen: text.length, source: { offset: 0, len: text.length, block: 0 } } as unknown as Preview;
  };
  const running = (id: string, input: Preview): ToolCall =>
    ({ id, name: "Bash", input, subject: "$env:PATH", time: null, result: null, job: null, jobState: null, reports: [] }) as unknown as ToolCall;
  const liveWith = (foreground: { toolUseId: string; taskId: string }[]) =>
    act(() => useHive.setState({ live: { s: { foreground, decisions: [] } as unknown as LiveState } }));

  beforeEach(() => {
    fake = createFake({ now: Date.now() });
    setIpc(fake);
    fake.taskOutput = async () => ({ text: "tick 1\n", from: 0, to: 7, cut: false });
  });

  test("the shell's sheet shows the whole command, every line, once its call is read", async () => {
    fake.toolCall = async () => running(CALL, inputOf({ command: LONG }));
    render(<ShellCommand session="s" call={CALL} />);
    const block = await screen.findByRole("group", { name: "Command" });
    expect(block.querySelector("pre")?.textContent).toBe(LONG);
    expect(within(block).getByRole("button", { name: "Copy command" })).toBeTruthy();
  });

  test("a call not in the transcript yet shows nothing, and is asked for again as the session grows", async () => {
    let asked = 0;
    fake.toolCall = async () => {
      asked += 1;
      if (asked === 1) throw "there is no such call";
      return running(CALL, inputOf({ command: LONG }));
    };
    render(<ShellCommand session="s" call={CALL} />);
    await act(async () => {});
    expect(screen.queryByRole("group", { name: "Command" })).toBeNull();
    act(() => useHive.setState({ sessions: { s: { items: [] } as never } }));
    expect(await screen.findByRole("group", { name: "Command" })).toBeTruthy();
  });

  test("a running call with a task follows its output; with none it says what it always did", async () => {
    fake.toolCall = async () => running(CALL, inputOf({ command: "sleep 9" }));
    liveWith([]);
    render(<Inspector session="s" id={CALL} root={null} />);
    expect(await screen.findByText("No result has been written yet.")).toBeTruthy();
    liveWith([{ toolUseId: CALL, taskId: "t1" }]);
    expect(await screen.findByText(/tick 1/)).toBeTruthy();
    expect(screen.queryByText("No result has been written yet.")).toBeNull();
  });

  test("another call's task is not followed", async () => {
    fake.toolCall = async () => running(CALL, inputOf({ command: "sleep 9" }));
    liveWith([{ toolUseId: "toolu_other", taskId: "t9" }]);
    render(<Inspector session="s" id={CALL} root={null} />);
    expect(await screen.findByText("No result has been written yet.")).toBeTruthy();
  });
});

describe("the file browser (item 154)", () => {
  let fake: Fake;
  const ROOT = "E:\\p";
  const pane = (open = true) => render(<FilePane session="s" project={PROJECT} root={ROOT} open={open} />);

  beforeEach(() => {
    fake = createFake({ now: Date.now() });
    fake.projectFiles = {
      "": [
        { name: "src", kind: "folder" },
        { name: "out", kind: "link" },
        { name: "README.md", kind: "file" },
      ],
      src: [{ name: "main.rs", kind: "file" }],
    };
    setIpc(fake);
    act(() => useHive.setState({ filesOpen: {}, sheet: null }));
  });

  const reads = () => fake.calls.filter((c) => c.startsWith("listFolder"));

  test("a folder's entries are read as it opens, not before", async () => {
    pane();
    const src = await screen.findByRole("button", { name: "src" });
    expect(reads()).toEqual([`listFolder ${ROOT} `]);
    fireEvent.click(src);
    expect(await screen.findByRole("button", { name: "main.rs" })).toBeTruthy();
    expect(reads()).toEqual([`listFolder ${ROOT} `, `listFolder ${ROOT} src`]);
    fireEvent.click(src);
    expect(screen.queryByRole("button", { name: "main.rs" })).toBeNull();
  });

  test("a folder stays open across the panel's going and coming, as the tabs change", async () => {
    const { unmount } = pane();
    fireEvent.click(await screen.findByRole("button", { name: "src" }));
    await screen.findByRole("button", { name: "main.rs" });
    unmount();
    pane();
    expect(await screen.findByRole("button", { name: "main.rs" })).toBeTruthy();
  });

  test("a click on a file opens it in the sheet, by its path from the project's folder", async () => {
    pane();
    fireEvent.click(await screen.findByRole("button", { name: "src" }));
    fireEvent.click(await screen.findByRole("button", { name: "main.rs" }));
    expect(useHive.getState().sheet).toEqual({ session: "s", kind: "source", root: ROOT, path: "src/main.rs" });
  });

  test("a link is shown and opens nothing", async () => {
    pane();
    const link = await screen.findByText("out");
    expect(link.closest("button")).toBeNull();
    fireEvent.click(link);
    expect(useHive.getState().sheet).toBeNull();
    expect(reads()).toHaveLength(1);
  });

  test("folded, it keeps its header and reads nothing, and the header brings it back", async () => {
    pane(false);
    expect(screen.getByRole("button", { name: "Project files" }).getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByRole("separator")).toBeNull();
    expect(reads()).toEqual([]);
  });

  test("Refresh reads the open folders again", async () => {
    pane();
    await screen.findByRole("button", { name: "src" });
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() => expect(reads()).toHaveLength(2));
  });

  test("the divider steps with the keys and a double click goes back to the default", async () => {
    pane();
    const grip = screen.getByRole("separator", { name: "Resize the file list" });
    expect(grip.getAttribute("aria-valuenow")).toBe(String(FILE_PANE_HEIGHT_DEFAULT));
    fireEvent.keyDown(grip, { key: "ArrowUp" });
    await waitFor(() => expect(fake.calls).toContain(`setFilePaneHeight ${FILE_PANE_HEIGHT_DEFAULT + 24}`));
    fireEvent.doubleClick(grip);
    await waitFor(() => expect(fake.calls).toContain("setFilePaneHeight null"));
  });

  test("a file in the sheet: its text, read-only, with no Run; cut and binary say so", async () => {
    fake.readFile = async () => ({ text: "cargo test\ncargo build", fullLen: 21, binary: false, version: null });
    const { unmount } = render(<SourceFile root={ROOT} path="run.txt" />);
    expect((await screen.findByText(/cargo test/)).textContent).toContain("cargo build");
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(lineButtons()).toHaveLength(0);
    unmount();
    fake.readFile = async () => ({ text: "start", fullLen: 9_000_000, binary: false, version: null });
    const cut = render(<SourceFile root={ROOT} path="big.txt" />);
    expect(await screen.findByText(/Only the start of this file/)).toBeTruthy();
    cut.unmount();
    fake.readFile = async () => ({ text: "", fullLen: 9, binary: true, version: null });
    render(<SourceFile root={ROOT} path="a.exe" />);
    expect(await screen.findByText(/not text/)).toBeTruthy();
  });
});

describe("the CLAUDE.md viewer and editor (item 157)", () => {
  let fake: Fake;
  const NAME = "p";
  const open = () => {
    act(() => useHive.setState({ claudeMdOpen: PROJECT, claudeMdDirty: false, claudeMdLeaving: false, overview: { chat: { folder: "", folders: [] }, tiles: [{ key: PROJECT, name: NAME, path: "E:\\p" }] } as never }));
    return render(<ClaudeMdDialog project={PROJECT} name={NAME} />);
  };
  const edit = () => fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  const box = () => screen.findByRole("textbox") as Promise<HTMLTextAreaElement>;
  const saves = () => fake.calls.filter((c) => c.startsWith("claudeMdSave"));

  beforeEach(() => {
    fake = createFake({ now: Date.now() });
    setIpc(fake);
  });

  test("it opens on the project's file, formatted, and toggles to its text", async () => {
    open();
    expect((await screen.findByRole("heading", { name: "The project" })).tagName).toBe("H1");
    expect(screen.getByText("E:\\p\\CLAUDE.md")).toBeTruthy();
    expect(screen.queryByRole("textbox")).toBeNull();
    edit();
    expect((await box()).value).toBe("# The project\n");
    fireEvent.click(screen.getByRole("button", { name: "Formatted" }));
    expect(screen.getByRole("heading", { name: "The project" })).toBeTruthy();
  });

  test("Save writes what was typed, with the version it read, and only when something changed", async () => {
    open();
    await screen.findByRole("heading", { name: "The project" });
    edit();
    const save = screen.getByRole("button", { name: "Save" }) as HTMLButtonElement;
    expect(save.disabled).toBe(true);
    fireEvent.change(await box(), { target: { value: "# Changed\n" } });
    expect(save.disabled).toBe(false);
    fireEvent.click(save);
    await screen.findByText("Saved");
    expect(saves()).toEqual([`claudeMdSave project E:\\p "# Changed\\n" 1`]);
    expect(fake.claudeMd.project.text).toBe("# Changed\n");
    expect(save.disabled).toBe(true);
  });

  test("a file that changed on disk is refused, what was typed stays, and it can be read again", async () => {
    open();
    await screen.findByRole("heading", { name: "The project" });
    edit();
    fireEvent.change(await box(), { target: { value: "mine" } });
    fake.claudeMd.project = { ...fake.claudeMd.project, text: "a session wrote this", version: "9" };
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect((await screen.findByRole("alert")).textContent).toContain("changed on disk");
    expect((await box()).value).toBe("mine");
    expect(fake.claudeMd.project.text).toBe("a session wrote this");
    fireEvent.click(screen.getByRole("button", { name: "Load the file again" }));
    await waitFor(async () => expect((await box()).value).toBe("a session wrote this"));
  });

  test("the global file is its own, a missing one says a Save makes it, and a first Save has no version", async () => {
    open();
    await screen.findByRole("heading", { name: "The project" });
    fireEvent.click(screen.getByRole("tab", { name: /^Global/ }));
    expect(await screen.findByText(/There is no file here yet/)).toBeTruthy();
    edit();
    fireEvent.change(await box(), { target: { value: "# Mine" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByText("Saved");
    expect(saves()).toEqual([`claudeMdSave global E:\\p "# Mine" null`]);
  });

  test("typing is kept across a switch of file, and the tab says it is unsaved", async () => {
    open();
    await screen.findByRole("heading", { name: "The project" });
    edit();
    fireEvent.change(await box(), { target: { value: "unsaved" } });
    fireEvent.click(screen.getByRole("tab", { name: /^Global/ }));
    await waitFor(() => expect(screen.getByRole("tab", { name: /^This project \*/ })).toBeTruthy());
    fireEvent.click(screen.getByRole("tab", { name: /^This project \*/ }));
    expect((await box()).value).toBe("unsaved");
  });

  test("Close with changes asks first; Keep editing keeps them and Discard closes", async () => {
    open();
    await screen.findByRole("heading", { name: "The project" });
    edit();
    fireEvent.change(await box(), { target: { value: "unsaved" } });
    await waitFor(() => expect(useHive.getState().claudeMdDirty).toBe(true));
    fireEvent.click(screen.getByRole("button", { name: /^Close/ }));
    expect(useHive.getState().claudeMdOpen).toBe(PROJECT);
    fireEvent.click(screen.getByRole("button", { name: "Keep editing" }));
    expect((await box()).value).toBe("unsaved");
    fireEvent.click(screen.getByRole("button", { name: /^Close/ }));
    fireEvent.click(screen.getByRole("button", { name: "Discard" }));
    expect(useHive.getState().claudeMdOpen).toBeNull();
    expect(saves()).toEqual([]);
  });

  test("Close with nothing changed closes, and the dialog covers a preview page", async () => {
    open();
    await screen.findByRole("heading", { name: "The project" });
    expect(previewCovered(useHive.getState())).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: /^Close/ }));
    expect(useHive.getState().claudeMdOpen).toBeNull();
  });

  test("the formatted view has no Run: the text is the user's, not a reply's", async () => {
    fake.claudeMd.project = { ...fake.claudeMd.project, text: "```bash\ncargo test\n```\n" };
    open();
    await screen.findByRole("button", { name: /Copy/ });
    expect(lineButtons()).toHaveLength(0);
  });
});

describe("a project's spend (item 158)", () => {
  const model = { model: "claude-opus-5-5", micros: 12_340_000, input: 1_000, output: 2_000, cacheRead: 3_000_000, cacheCreation: 4_000 };
  let fake: Fake;
  const show = (spend: ProjectSpend, sessions: SessionSpend[], live: Record<string, unknown> = {}, active = 1) => {
    fake.spends[PROJECT] = { spend, sessions };
    act(() => useHive.setState({ overview: { chat: { folder: "", folders: [] }, tiles: [{ key: PROJECT, name: "p", path: "E:\\p", sessions: [], lastActiveMs: active }] } as never, live: live as never }));
    return render(<Spend projects={[PROJECT]} />);
  };

  beforeEach(() => {
    fake = createFake({ now: Date.now() });
    setIpc(fake);
  });

  test("the header shows the project's dollars, and the breakdown is a click away", async () => {
    show({ micros: 12_340_000, models: [model], counted: 3, leftOut: 2 }, []);
    const button = await screen.findByRole("button", { name: "$12.34" });
    expect(screen.queryByRole("group", { name: "What this project has spent" })).toBeNull();
    fireEvent.click(button);
    const more = screen.getByRole("group", { name: "What this project has spent" });
    expect(more.textContent).toContain("claude-opus-5-5");
    expect(more.textContent).toContain((3_000_000).toLocaleString());
    expect(more.textContent).toContain("3 sessions counted");
    expect(more.textContent).toContain("2 left out");
    expect(more.textContent).toContain("not your plan's bill");
  });

  test("a live session's newer total counts over what its transcript said", async () => {
    show(
      { micros: 1_000_000, models: [], counted: 1, leftOut: 0 },
      [{ id: "a", costMicros: 1_000_000, baseMicros: null }, { id: "b", costMicros: null, baseMicros: null }],
      { a: { turns: 2, spendUsd: 1.5 }, b: { turns: 1, spendUsd: 0.25 } },
    );
    expect(await screen.findByRole("button", { name: "$1.75" })).toBeTruthy();
  });

  /** Review finding 6: a new fork's total holds its parent's, and it has no figure of its own yet. */
  test("a live fork with no figure yet counts only what it adds", async () => {
    show(
      { micros: 5_000_000, models: [], counted: 1, leftOut: 1 },
      [{ id: "parent", costMicros: 5_000_000, baseMicros: null }, { id: "fork", costMicros: null, baseMicros: 5_000_000 }],
      { fork: { turns: 1, spendUsd: 5.1 } },
    );
    expect(await screen.findByRole("button", { name: "$5.10" })).toBeTruthy();
  });

  test("a session's total read as less than its transcript's never takes the sum down", async () => {
    show({ micros: 1_000_000, models: [], counted: 1, leftOut: 0 }, [{ id: "a", costMicros: 1_000_000, baseMicros: null }], { a: { turns: 1, spendUsd: 0.5 } });
    expect(await screen.findByRole("button", { name: "$1.00" })).toBeTruthy();
  });

  test("with nothing counted it shows nothing", async () => {
    const { container } = show({ micros: 0, models: [], counted: 0, leftOut: 4 }, []);
    await waitFor(() => expect(fake.calls).toContain(`projectSpend ${PROJECT}`));
    expect(container.textContent).toBe("");
  });

  test("it reads again as the project's sessions grow", async () => {
    const view = show({ micros: 1_000_000, models: [], counted: 1, leftOut: 0 }, []);
    await screen.findByRole("button", { name: "$1.00" });
    fake.spends[PROJECT] = { spend: { micros: 2_000_000, models: [], counted: 1, leftOut: 0 }, sessions: [] };
    act(() => useHive.setState({ overview: { chat: { folder: "", folders: [] }, tiles: [{ key: PROJECT, name: "p", path: "E:\\p", sessions: [], lastActiveMs: 2 }] } as never }));
    expect(await screen.findByRole("button", { name: "$2.00" })).toBeTruthy();
    view.unmount();
  });
});

describe("a daily goal on the 7-day limit (item 159)", () => {
  const DAY = 86_400_000;
  const NOW = 1_800_000_000_000;
  const goal: UsageGoal = { perDay: 14, notify: true, within: 5 };
  /** A window in its `day`th day, half way through that day. */
  const window = (used: number, day: number): UsageWindow => ({ used, resetsAt: Math.round((NOW + (7 - day + 0.5) * DAY) / 1000) });

  test("the user's example: 14% a day, on day 4, 35% used, 56% is the goal and the gap is green", () => {
    const today = goalNow(window(0.35, 4), goal, NOW)!;
    expect(today).toEqual({ day: 4, share: 0.56 });
    const parts = goalParts(0.35, today);
    expect(parts.filled).toBeCloseTo(35);
    expect(parts.room).toBeCloseTo(21);
    expect(parts.over).toBe(0);
    expect(goalText(0.35, today)).toBe("day 4, goal 56%, 21% left today");
  });

  test("over the goal, what is over shows red and there is no room", () => {
    const today = goalNow(window(0.7, 4), goal, NOW)!;
    const parts = goalParts(0.7, today);
    expect(parts.filled).toBeCloseTo(56);
    expect(parts.over).toBeCloseTo(14);
    expect(parts.room).toBe(0);
    expect(goalText(0.7, today)).toBe("day 4, goal 56%, 14% over");
  });

  test("a day counts from the window's start, and the goal stops at 100%", () => {
    expect(goalNow(window(0, 1), goal, NOW)?.day).toBe(1);
    expect(goalNow(window(0, 7), goal, NOW)).toEqual({ day: 7, share: 0.98 });
    // The first moment and the last of a window.
    const at = (leftMs: number) => goalNow({ used: 0, resetsAt: (NOW + leftMs) / 1000 }, goal, NOW)?.day;
    expect(at(7 * DAY)).toBe(1);
    expect(at(6 * DAY)).toBe(2);
    expect(at(1000)).toBe(7);
    expect(goalNow(window(0, 7), { ...goal, perDay: 20 }, NOW)?.share).toBe(1);
  });

  test("no goal, no reset known, or a window started again shows none", () => {
    expect(goalNow(window(0.1, 2), null, NOW)).toBeNull();
    expect(goalNow({ used: 0.1, resetsAt: null }, goal, NOW)).toBeNull();
    expect(goalNow({ used: 0.1, resetsAt: NOW / 1000 - 1 }, goal, NOW)).toBeNull();
    expect(goalNow(null, goal, NOW)).toBeNull();
  });

  test("the notice comes near the goal, again over it, each once a day, and only when asked", () => {
    const told = new Set<string>();
    expect(goalNotice(window(0.5, 4), goal, NOW, told)).toBeNull();
    expect(goalNotice(window(0.52, 4), goal, NOW, told)).toBe("The 7-day limit is at 52%, close to today's goal of 56% (day 4).");
    expect(goalNotice(window(0.53, 4), goal, NOW, told)).toBeNull();
    expect(goalNotice(window(0.6, 4), goal, NOW, told)).toBe("The 7-day limit is at 60%, over today's goal of 56% (day 4).");
    expect(goalNotice(window(0.61, 4), goal, NOW, told)).toBeNull();
    // The next day raises the goal: 60% is 10 under 70%, not close.
    expect(goalNotice(window(0.6, 5), goal, NOW, told)).toBeNull();
    expect(goalNotice(window(0.66, 5), goal, NOW, told)).toContain("close to today's goal of 70%");
    expect(goalNotice(window(0.9, 4), { ...goal, notify: false }, NOW, new Set())).toBeNull();
  });

  test("exactly at the goal is close, not over; the edge of `within` counts as close", () => {
    expect(goalNotice(window(0.56, 4), goal, NOW, new Set())).toContain("close to");
    expect(goalNotice(window(0.51, 4), goal, NOW, new Set())).toContain("close to");
  });

  const report = (used: number) => ({ fiveHour: null, sevenDay: { used, resetsAt: Math.round((Date.now() + 3.5 * DAY) / 1000) }, seenMs: Date.now() });

  test("the 7d bar shows the goal's parts and says them, and the 5h bar has none", () => {
    act(() =>
      useHive.setState({
        settings: { usageGoal: goal, planUsage: { ...report(0.35), fiveHour: { used: 0.1, resetsAt: null } } } as never,
        usageFresh: true,
      }),
    );
    render(<Usage />);
    expect(document.querySelectorAll(".usage-room")).toHaveLength(1);
    expect(document.querySelectorAll(".usage-over")).toHaveLength(0);
    expect(screen.getByRole("meter", { name: "7-day limit" }).getAttribute("aria-valuetext")).toContain("goal 56%");
    expect(screen.getByRole("meter", { name: "5-hour limit" }).getAttribute("aria-valuetext")).not.toContain("goal");
  });

  test("with no goal the bar is as it was", () => {
    act(() => useHive.setState({ settings: { usageGoal: null, planUsage: report(0.9) } as never, usageFresh: true }));
    render(<Usage />);
    expect(document.querySelectorAll(".usage-room, .usage-over, .has-goal")).toHaveLength(0);
    expect(document.querySelectorAll(".usage-bar.high")).toHaveLength(1);
  });
});

describe("working with a session in the CLAUDE.md editor (items 160 and 161)", () => {
  let fake: Fake;
  const open = () => {
    act(() => useHive.setState({ claudeMdOpen: PROJECT, claudeMdDirty: false, claudeMdLeaving: false, claudeMdEdits: [], overview: { chat: { folder: "", folders: [] }, tiles: [{ key: PROJECT, name: "p", path: "E:\\p" }] } as never }));
    return render(<ClaudeMdPane project={PROJECT} name="p" />);
  };
  const told = () => fake.calls.filter((c) => c.startsWith("claudeMdEditor"));
  const editBox = async () => {
    await screen.findByRole("heading", { name: "The project" });
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    return (await screen.findByRole("textbox")) as HTMLTextAreaElement;
  };

  beforeEach(() => {
    fake = createFake({ now: Date.now() });
    setIpc(fake);
  });

  test("each tab says about how many tokens its file costs, and the count follows the typing", async () => {
    fake.claudeMd.global = { ...fake.claudeMd.global, text: "x".repeat(4000), version: "1" };
    open();
    expect((await screen.findByRole("tab", { name: /Global/ })).textContent).toContain("about");
    await waitFor(() => expect(screen.getByRole("tab", { name: /Global/ }).textContent).toContain("about 1,000 tokens"));
    const box = await editBox();
    fireEvent.change(box, { target: { value: "y".repeat(8000) } });
    expect(screen.getByRole("tab", { name: /This project/ }).textContent).toContain("about 2,000 tokens");
  });

  test("characters, not bytes or UTF-16 units, as core counts", () => {
    expect(aboutTokens("")).toBe(0);
    expect(aboutTokens("abcde")).toBe(2);
    expect(aboutTokens(String.fromCodePoint(0x1f600).repeat(4))).toBe(1);
  });

  test("core is told the unsaved text and the highlight, and nothing as the editor closes", async () => {
    const { unmount } = open();
    const box = await editBox();
    fireEvent.change(box, { target: { value: "# Changed here" } });
    box.setSelectionRange(2, 9);
    fireEvent.select(box);
    fireEvent.blur(box);
    await waitFor(() => expect(told().at(-1)).toContain('"text":"Changed"'));
    const last = JSON.parse(told().at(-1)!.split(` ${PROJECT} `)[1]!) as EditorState;
    expect(last.projectDraft).toBe("# Changed here");
    expect(last.globalDraft).toBeNull();
    expect(last.highlight).toEqual({ file: "project", start: 2, text: "Changed" });
    unmount();
    // Gone from view with unsaved text, core keeps it (review finding 2); with none, it is over.
    expect(told().at(-1)).not.toContain(" null");
    forgetAway();
    const clean = open();
    await screen.findByRole("heading", { name: "The project" });
    clean.unmount();
    expect(told().at(-1)).toBe(`claudeMdEditor ${PROJECT} null`);
  });

  test("a highlight's place is counted in bytes, which core cuts by", () => {
    const file = { read: { text: "", path: "", version: "1" }, draft: `${String.fromCodePoint(0x4e16)}ab`, problem: null, saved: false };
    const none = { read: null, draft: "", problem: null, saved: false };
    expect(editorState({ project: file, global: none }, { file: "project", start: 1, end: 3 }).highlight).toEqual({ file: "project", start: 3, text: "ab" });
  });

  test("the highlight stays drawn when the focus goes to the chat, and goes when it is cleared", async () => {
    open();
    const box = await editBox();
    // React reads a selection from the key or the mouse, on the box that has the focus.
    act(() => box.focus());
    box.setSelectionRange(2, 9);
    fireEvent.keyUp(box);
    expect(document.querySelector(".claude-md-backdrop mark")).toBeNull();
    act(() => box.blur());
    expect(document.querySelector(".claude-md-backdrop mark")?.textContent).toBe("The pro");
    act(() => box.focus());
    box.setSelectionRange(3, 3);
    fireEvent.keyUp(box);
    act(() => box.blur());
    expect(document.querySelector(".claude-md-backdrop mark")).toBeNull();
  });

  test("an accepted change arrives in the editor unsaved, and only Save writes", async () => {
    open();
    await screen.findByRole("heading", { name: "The project" });
    act(() => useHive.setState({ claudeMdEdits: [{ project: PROJECT, file: "project", text: "# From the session\n", serial: 1, arrivedMs: 0, version: null }] }));
    const box = (await screen.findByRole("textbox")) as HTMLTextAreaElement;
    await waitFor(() => expect(box.value).toBe("# From the session\n"));
    expect(fake.calls.filter((c) => c.startsWith("claudeMdSave"))).toEqual([]);
    expect(useHive.getState().claudeMdEdits).toEqual([]);
    expect((screen.getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(false);
    expect(screen.getByRole("tab", { name: /This project \*/ })).toBeTruthy();
  });

  test("a change to the other file shows that file", async () => {
    open();
    await screen.findByRole("heading", { name: "The project" });
    await waitFor(() => expect(screen.getByRole("tab", { name: /Global/ }).textContent).toContain("about"));
    act(() => useHive.setState({ claudeMdEdits: [{ project: PROJECT, file: "global", text: "# Global now", serial: 2, arrivedMs: 0, version: null }] }));
    const box = (await screen.findByRole("textbox")) as HTMLTextAreaElement;
    await waitFor(() => expect(box.value).toBe("# Global now"));
    expect(screen.getByRole("tab", { name: /Global/ }).getAttribute("aria-selected")).toBe("true");
  });

  test("a change for another project waits", async () => {
    open();
    await screen.findByRole("heading", { name: "The project" });
    act(() => useHive.setState({ claudeMdEdits: [{ project: "E:\\other", file: "project", text: "elsewhere", serial: 3, arrivedMs: 0, version: null }] }));
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(useHive.getState().claudeMdEdits[0]?.serial).toBe(3);
  });

  test("the smallest edit is what differs", () => {
    expect(difference("abcdef", "abXYef")).toEqual({ from: 2, to: 4, words: "XY" });
    expect(difference("abc", "abc")).toEqual({ from: 3, to: 3, words: "" });
    expect(difference("abc", "")).toEqual({ from: 0, to: 3, words: "" });
    expect(difference("", "new")).toEqual({ from: 0, to: 0, words: "new" });
    expect(difference("aaa", "aa")).toEqual({ from: 2, to: 3, words: "" });
  });

  test("a CLAUDE.md proposal's card says Accept does not write", () => {
    const card = (file: "project" | "global"): ProposalCard => ({
      requestId: "r1",
      project: PROJECT,
      change: { kind: "claudeMd", file, whole: false, what: "the section \"Layout\" of", before: "old", after: "new", start: 0 },
      summary: "Renames the layout.",
      sinceMs: 0,
    });
    const { unmount } = render(<ProposalRow session="s" card={card("project")} />);
    const row = screen.getByRole("region", { name: 'Change the section "Layout" of this project\'s CLAUDE.md?' });
    expect(row.textContent).toContain("unsaved");
    expect(row.textContent).toContain("old");
    expect(row.textContent).toContain("new");
    expect(screen.queryByRole("button", { name: "Run" })).toBeNull();
    unmount();
    render(<ProposalRow session="s" card={card("global")} />);
    expect(screen.getByRole("region", { name: /the global CLAUDE.md/ })).toBeTruthy();
  });
});

describe("undo and redo in the CLAUDE.md editor (item 162)", () => {
  let fake: Fake;
  const button = (name: string) => screen.getByRole("button", { name }) as HTMLButtonElement;
  const open = async () => {
    act(() => useHive.setState({ claudeMdOpen: PROJECT, claudeMdDirty: false, claudeMdLeaving: false, claudeMdEdits: [], overview: { chat: { folder: "", folders: [] }, tiles: [{ key: PROJECT, name: "p", path: "E:\\p" }] } as never }));
    render(<ClaudeMdPane project={PROJECT} name="p" />);
    await screen.findByRole("heading", { name: "The project" });
    await waitFor(() => expect(screen.getByRole("tab", { name: /^Global/ }).textContent).toContain("about"));
    fireEvent.click(button("Edit"));
    return (await screen.findByRole("textbox")) as HTMLTextAreaElement;
  };
  /** Typing as steps of their own: each with a longer pause before it than joins them. */
  const type = (box: HTMLTextAreaElement, words: string) => {
    act(() => {
      vi.advanceTimersByTime(TYPING_GAP_MS + 1);
    });
    fireEvent.change(box, { target: { value: words } });
  };
  const ORIGINAL = "# The project\n";

  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(1_000_000);
    fake = createFake({ now: Date.now() });
    setIpc(fake);
  });
  afterEach(() => vi.useRealTimers());

  test("the buttons step back and forward, and are off with nothing to do", async () => {
    const box = await open();
    expect(button("Undo").disabled).toBe(true);
    expect(button("Redo").disabled).toBe(true);
    type(box, "one");
    vi.setSystemTime(Date.now() + TYPING_GAP_MS + 1);
    type(box, "two");
    fireEvent.click(button("Undo"));
    expect(box.value).toBe("one");
    expect(button("Redo").disabled).toBe(false);
    fireEvent.click(button("Undo"));
    expect(box.value).toBe(ORIGINAL);
    expect(button("Undo").disabled).toBe(true);
    fireEvent.click(button("Redo"));
    fireEvent.click(button("Redo"));
    expect(box.value).toBe("two");
    expect(button("Redo").disabled).toBe(true);
  });

  test("Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z work from the box, and the browser's own undo stays out", async () => {
    const box = await open();
    type(box, "one");
    expect(fireEvent.keyDown(box, { key: "z", ctrlKey: true })).toBe(false);
    expect(box.value).toBe(ORIGINAL);
    fireEvent.keyDown(box, { key: "y", ctrlKey: true });
    expect(box.value).toBe("one");
    fireEvent.keyDown(box, { key: "z", ctrlKey: true });
    fireEvent.keyDown(box, { key: "Z", ctrlKey: true, shiftKey: true });
    expect(box.value).toBe("one");
  });

  test("the box's menu's Undo comes here too", async () => {
    const box = await open();
    type(box, "one");
    const asked = new InputEvent("beforeinput", { inputType: "historyUndo", bubbles: true, cancelable: true });
    act(() => {
      box.dispatchEvent(asked);
    });
    expect(asked.defaultPrevented).toBe(true);
    expect(box.value).toBe(ORIGINAL);
  });

  test("each file has its own, kept across a switch of file and the formatted view", async () => {
    const box = await open();
    type(box, "project text");
    fireEvent.click(screen.getByRole("tab", { name: /^Global/ }));
    const global = (await screen.findByRole("textbox")) as HTMLTextAreaElement;
    expect(button("Undo").disabled).toBe(true);
    type(global, "global text");
    fireEvent.click(screen.getByRole("tab", { name: /^This project/ }));
    fireEvent.click(button("Formatted"));
    fireEvent.click(button("Undo"));
    fireEvent.click(button("Edit"));
    expect(((await screen.findByRole("textbox")) as HTMLTextAreaElement).value).toBe(ORIGINAL);
    fireEvent.click(screen.getByRole("tab", { name: /^Global/ }));
    expect(((await screen.findByRole("textbox")) as HTMLTextAreaElement).value).toBe("global text");
  });

  test("a session's accepted change is one step to undo", async () => {
    const box = await open();
    act(() => useHive.setState({ claudeMdEdits: [{ project: PROJECT, file: "project", text: "from the session", serial: 9, arrivedMs: 0, version: null }] }));
    await waitFor(() => expect(box.value).toBe("from the session"));
    fireEvent.click(button("Undo"));
    expect(box.value).toBe(ORIGINAL);
    expect(fake.calls.filter((c) => c.startsWith("claudeMdSave"))).toEqual([]);
  });

  test("undoing back to what is saved leaves nothing to save, and undo outlasts a Save", async () => {
    const box = await open();
    type(box, "one");
    expect(button("Save").disabled).toBe(false);
    fireEvent.click(button("Undo"));
    expect(button("Save").disabled).toBe(true);
    expect(screen.queryByRole("tab", { name: /\*/ })).toBeNull();
    fireEvent.click(button("Redo"));
    fireEvent.click(button("Save"));
    await screen.findByText("Saved");
    fireEvent.click(button("Undo"));
    expect(box.value).toBe(ORIGINAL);
    expect(button("Save").disabled).toBe(false);
    expect(fake.claudeMd.project.text).toBe("one");
  });

  test("Load the file again can be undone", async () => {
    const box = await open();
    type(box, "mine");
    fake.claudeMd.project = { ...fake.claudeMd.project, text: "a session wrote this", version: "9" };
    fireEvent.click(button("Save"));
    fireEvent.click(await screen.findByRole("button", { name: "Load the file again" }));
    await waitFor(() => expect(box.value).toBe("a session wrote this"));
    fireEvent.click(button("Undo"));
    expect(box.value).toBe("mine");
  });

  test("an undo clears the highlight, whose place no longer holds", async () => {
    const box = await open();
    type(box, "some words");
    act(() => box.focus());
    box.setSelectionRange(0, 4);
    fireEvent.keyUp(box);
    act(() => box.blur());
    expect(document.querySelector(".claude-md-backdrop mark")).not.toBeNull();
    fireEvent.click(button("Undo"));
    expect(document.querySelector(".claude-md-backdrop mark")).toBeNull();
  });
});

describe("a file's edit history (item 162)", () => {
  test("typing with no long pause is one step, and a pause or an outside change starts another", () => {
    let h = recorded(NO_HISTORY, "a", 1000);
    expect(h.past).toEqual(["a"]);
    h = recorded(h, "ab", 1000 + TYPING_GAP_MS - 1);
    expect(h.past).toEqual(["a"]);
    h = recorded(h, "abc", 1000 + 2 * TYPING_GAP_MS);
    expect(h.past).toEqual(["a", "abc"]);
    h = recorded(h, "abcd", null);
    expect(h.past).toEqual(["a", "abc", "abcd"]);
    expect(recorded(h, "x", 1000 + 2 * TYPING_GAP_MS + 1).past).toHaveLength(4);
  });

  test("a new change ends the redo, and typing after an undo is a step of its own", () => {
    const h = recorded(NO_HISTORY, "a", 1000);
    const back = undone(h, "ab")!;
    expect(back.text).toBe("a");
    expect(back.history.future).toEqual(["ab"]);
    const again = recorded(back.history, "a", 1001);
    expect(again.future).toEqual([]);
    expect(again.past).toEqual(["a"]);
  });

  test("it keeps its most steps, dropping the oldest", () => {
    let h = NO_HISTORY;
    for (let i = 0; i <= HISTORY_MAX; i += 1) h = recorded(h, `${i}`, null);
    expect(h.past).toHaveLength(HISTORY_MAX);
    expect(h.past[0]).toBe("1");
  });

  test("nothing to undo or redo is none", () => {
    expect(undone(NO_HISTORY, "a")).toBeNull();
    expect(redone(NO_HISTORY, "a")).toBeNull();
  });

  test("the keys", () => {
    const key = (key: string, more = {}) => historyKey({ key, ctrlKey: true, shiftKey: false, altKey: false, ...more });
    expect(key("z")).toBe("undo");
    expect(key("Z", { shiftKey: true })).toBe("redo");
    expect(key("y")).toBe("redo");
    expect(key("y", { shiftKey: true })).toBeNull();
    expect(key("z", { altKey: true })).toBeNull();
    expect(key("z", { ctrlKey: false })).toBeNull();
    expect(key("a")).toBeNull();
  });
});
