// Phase 7b.19: the nineteenth dogfooding batch.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";

import chatCss from "./chat/chat.css?raw";
import { languageOfFile } from "./chat/code";
import { ContextDialog, filtered } from "./chat/ContextDialog";
import { SourceFile } from "./chat/FilePane";
import { createFake, type Fake } from "./fake";
import type { ContextBreakdown, ContextPart } from "./generated/core";
import { setIpc } from "./ipc";
import { previewCovered, useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake();
  setIpc(fake);
});

afterEach(() => cleanup());

/** The block of one selector in a stylesheet. */
function rule(css: string, selector: string): string {
  const at = css.indexOf(`${selector} {`);
  expect(at, selector).toBeGreaterThanOrEqual(0);
  return css.slice(at, css.indexOf("}", at));
}

describe("item 183: the Context fact's count beside its label", () => {
  test("Compact keeps no top margin there, which would push the count a line down", () => {
    expect(rule(chatCss, ".facts dd.context-row")).toContain("align-items: baseline");
    expect(rule(chatCss, ".panel-more")).toContain("margin-top: 10px");
    expect(rule(chatCss, ".facts dd.context-row .context-compact")).toContain("margin-top: 0");
  });
});

describe("item 184: a list of the Context breakdown whole", () => {
  const part = (name: string, tokens: number, group: string | null = null, path: string | null = null, kind = "used"): ContextPart => ({ name, tokens, kind, group, path });
  const TOOLS = [
    part("mcp__claude_ai_Google_Drive__download_file_content_with_a_long_name", 900, "claude.ai Google Drive"),
    part("mcp__wiki__search", 300, "wiki"),
    part("mcp__wiki__read_page", 0, "wiki", null, "deferred"),
  ];
  const breakdown = { session: "s", total: 1200, max: 100_000, autoCompactAt: null, parts: [], messages: [], skills: [part("dataviz", 482, "built-in"), part("mine", 29, "projectSettings", "E:\\p\\.claude\\skills\\mine\\SKILL.md")], memoryFiles: [], mcpTools: TOOLS, agents: [], readMs: 0 } as ContextBreakdown;

  function open(list: "mcpTools" | "skills") {
    act(() => useHive.setState({ contexts: { s: breakdown }, contextList: { session: "s", list }, view: { kind: "session", project: "E:/p", session: "s" } }));
    render(<ContextDialog session="s" />);
  }

  test("shows each entry whole, with its server, and says one is not loaded", () => {
    open("mcpTools");
    const dialog = screen.getByRole("dialog", { name: "MCP tools" });
    expect(within(dialog).getByText(TOOLS[0]!.name)).toBeDefined();
    expect(within(dialog).getByRole("columnheader", { name: "Server" })).toBeDefined();
    expect(within(dialog).getAllByText("wiki")).toHaveLength(2);
    expect(within(dialog).getByText(/not loaded/)).toBeDefined();
  });

  test("filters on every word, in the name, the group or the path", () => {
    expect(filtered(TOOLS, "wiki").map((t) => t.name)).toEqual(["mcp__wiki__search", "mcp__wiki__read_page"]);
    expect(filtered(TOOLS, "WIKI read").map((t) => t.name)).toEqual(["mcp__wiki__read_page"]);
    expect(filtered(TOOLS, "drive").map((t) => t.name)).toEqual([TOOLS[0]!.name]);
    expect(filtered(breakdown.skills, "skills\\mine").map((s) => s.name)).toEqual(["mine"]);
    expect(filtered(TOOLS, "  ")).toBe(TOOLS);
    open("mcpTools");
    const dialog = screen.getByRole("dialog", { name: "MCP tools" });
    fireEvent.change(within(dialog).getByRole("searchbox"), { target: { value: "nothing like it" } });
    expect(within(dialog).getByText("Nothing matches.")).toBeDefined();
  });

  test("orders by size, or by name", () => {
    open("mcpTools");
    const dialog = screen.getByRole("dialog", { name: "MCP tools" });
    const names = () => within(dialog).getAllByRole("row").slice(1).map((r) => r.querySelector("td span")!.textContent);
    expect(names()[0]).toBe(TOOLS[0]!.name);
    fireEvent.click(within(dialog).getByRole("button", { name: "By name" }));
    expect(names()).toEqual(["mcp__claude_ai_Google_Drive__download_file_content_with_a_long_name", "mcp__wiki__read_page", "mcp__wiki__search"]);
  });

  test("a skill shows its source and its file", () => {
    open("skills");
    const dialog = screen.getByRole("dialog", { name: "Skills listed" });
    expect(within(dialog).getByRole("columnheader", { name: "Source" })).toBeDefined();
    expect(within(dialog).getByText("projectSettings")).toBeDefined();
    expect(within(dialog).getByText(/skills\\mine\\SKILL\.md/)).toBeDefined();
  });

  test("covers the preview, closes, and goes with its session", () => {
    open("mcpTools");
    expect(previewCovered(useHive.getState())).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: /Close/ }));
    expect(useHive.getState().contextList).toBeNull();
  });

  test("asks the session's process nothing", () => {
    open("mcpTools");
    expect(fake.calls.filter((c) => c.startsWith("readContext"))).toEqual([]);
  });
});

describe("item 181: a Markdown file from the project's files", () => {
  function shown(path: string, text: string) {
    setIpc({ ...fake, readFile: async () => ({ text, fullLen: text.length, binary: false }) } as never);
    render(<SourceFile root="E:/p" path={path} />);
  }

  test("opens formatted, and Text shows it as it is, coloured as Markdown", async () => {
    shown("docs/notes.md", "# A heading\n\nSome **bold** words.");
    expect(await screen.findByRole("heading", { name: "A heading" })).toBeDefined();
    expect(screen.getByRole("button", { name: "Formatted" }).getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "Text" }));
    await waitFor(() => expect(screen.queryByRole("heading", { name: "A heading" })).toBeNull());
    expect(document.querySelector("pre code")?.textContent).toContain("# A heading");
    fireEvent.click(screen.getByRole("button", { name: "Formatted" }));
    expect(screen.getByRole("heading", { name: "A heading" })).toBeDefined();
  });

  test("a file of another kind has no such choice", async () => {
    shown("src/main.rs", "fn main() {}");
    await waitFor(() => expect(document.querySelector("pre code")).not.toBeNull());
    expect(screen.queryByRole("button", { name: "Formatted" })).toBeNull();
  });

  test("one table of extensions serves the file sheet, the tool calls and the skills editor", () => {
    expect(languageOfFile("README.MD")).toBe("markdown");
    expect(languageOfFile("a/b.rs")).toBe("rust");
    expect(languageOfFile("Makefile")).toBeNull();
  });
});
