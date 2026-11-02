// Phase 7b.16. Item 150: a site card about a page already open says what allowing it reaches.
// Item 152: Run on a reply's code block.

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { Inspector } from "./chat/Inspector";
import { SiteRow } from "./chat/LiveRows";
import { Markdown } from "./chat/Markdown";
import { blockRuns, hasUnseen, isShellBlock, lineRuns, linesOf } from "./chat/runLines";
import { ShellCommand } from "./chat/Sheet";
import type { LiveState, Preview, SiteCard, ToolCall } from "./generated/core";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const PROJECT = "E:\\p";
const fence = (language: string, body: string) => "```" + language + "\n" + body + "\n```\n";
const show = (text: string, runIn: string | null = PROJECT) => render(<Markdown text={text} runIn={runIn} />);
const lineButtons = () => screen.queryAllByRole("button", { name: /^Type in the terminal/ });

afterEach(() => cleanup());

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

  test("a block with no label has it, and code in a language does not", () => {
    const { unmount } = show(fence("", "cargo test"));
    expect(lineButtons()).toHaveLength(1);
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
  test("the shell labels, and no label", () => {
    for (const label of ["bash", "sh", "powershell", "pwsh", "ps1", "cmd", null]) expect(isShellBlock(label)).toBe(true);
    for (const label of ["console", "rust", "json", "text"]) expect(isShellBlock(label)).toBe(false);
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
