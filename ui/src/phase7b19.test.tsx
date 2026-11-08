// Phase 7b.19: the nineteenth dogfooding batch.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import chatCss from "./chat/chat.css?raw";
import { languageOfFile } from "./chat/code";
import { ContextDialog, filtered } from "./chat/ContextDialog";
import { FilePane, SourceFile, wholePath } from "./chat/FilePane";
import { createFake, type Fake } from "./fake";
import type { ContextBreakdown, ContextPart, Tile } from "./generated/core";
import { App } from "./App";
import { groupOf } from "./chat/GroupTabs";
import { pinRows } from "./chat/Rail";
import { filterSections, railSections, subProjects } from "./chat/railRules";
import { findTile } from "./testTiles";
import { setIpc } from "./ipc";
import { previewCovered, useHive } from "./store";
import { targetFor } from "./chat/live";
import { SettingsPage } from "./chrome/Settings";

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

describe("item 182: a project file's right click", () => {
  async function pane() {
    setIpc({
      ...fake,
      listFolder: async (_root: string, folder: string) =>
        folder === ""
          ? { entries: [{ name: "src", kind: "folder" }, { name: "README.md", kind: "file" }], cut: false }
          : { entries: [{ name: "main.rs", kind: "file" }], cut: false },
    } as never);
    act(() => useHive.setState({ filesOpen: { "E:/p": ["src"] } }));
    render(<FilePane session="s" project="E:/p" root={"E:\\Dev\\p"} open />);
    return screen.findByRole("button", { name: "main.rs" });
  }
  const writes: string[] = [];
  beforeEach(() => {
    writes.length = 0;
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (text: string) => void writes.push(text) } });
  });

  // Since 7b.22's item 220 (pillar 1 amendment 2026-11-05) a file's menu also renames, moves and
  // deletes, each asked first; phase7b22 tests those.
  test("offers Explorer and both paths, and the writing actions after them", async () => {
    fireEvent.contextMenu(await pane(), { clientX: 10, clientY: 20 });
    const menu = screen.getByRole("menu");
    expect(within(menu).getAllByRole("menuitem").map((b) => b.textContent)).toEqual(["Open in Explorer", "Copy path", "Copy relative path", "Rename…", "Move to…", "Delete…"]);
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Open in Explorer" }));
    await waitFor(() => expect(fake.calls).toContain("revealInExplorer E:\\Dev\\p src/main.rs"));
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  });

  test("copies the whole path as Windows writes it, or the path in the project", async () => {
    fireEvent.contextMenu(await pane());
    fireEvent.click(within(screen.getByRole("menu")).getByRole("menuitem", { name: "Copy path" }));
    await waitFor(() => expect(writes).toEqual(["E:\\Dev\\p\\src\\main.rs"]));
    fireEvent.contextMenu(screen.getByRole("button", { name: "src" }));
    fireEvent.click(within(screen.getByRole("menu")).getByRole("menuitem", { name: "Copy relative path" }));
    await waitFor(() => expect(writes).toEqual(["E:\\Dev\\p\\src\\main.rs", "src"]));
  });

  test("Esc closes the menu and nothing behind it", async () => {
    const behind = vi.fn();
    window.addEventListener("keydown", behind);
    fireEvent.contextMenu(await pane());
    fireEvent.keyDown(within(screen.getByRole("menu")).getByRole("menuitem", { name: "Copy path" }), { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(behind).not.toHaveBeenCalled();
    window.removeEventListener("keydown", behind);
  });

  test("the head opens the project's own folder", async () => {
    await pane();
    fireEvent.click(screen.getByRole("button", { name: "Open the project's folder in Explorer" }));
    await waitFor(() => expect(fake.calls).toContain("revealInExplorer E:\\Dev\\p "));
  });

  test("a whole path joins the root and the parts with backslashes", () => {
    expect(wholePath("E:\\p\\", "a/b.txt")).toBe("E:\\p\\a\\b.txt");
    expect(wholePath("E:\\p", "")).toBe("E:\\p");
  });
});

describe("items 178 and 179: a project's name and place", () => {
  const tile = (name: string, extra: Partial<Tile> = {}): Tile =>
    ({ key: `E:\\${name}`, name, alias: null, parent: null, path: `E:\\${name}`, cell: { q: 0, r: 0 }, hue: 0, lastActiveMs: 0, sessions: [], live: 0, busy: 0, unsaved: 0, ...extra }) as Tile;

  test("a sub-project sits under its project in the rail, never in a section of its own", () => {
    const a = tile("a", { lastActiveMs: 1 });
    const b = tile("b", { parent: "E:\\a", live: 1 });
    const c = tile("c", { lastActiveMs: 3 });
    const s = railSections([a, b, c], ["E:\\b"], new Set());
    expect(s.pinned).toEqual([]);
    expect(s.live.map((t) => t.name)).toEqual(["a"]);
    expect(s.rest.map((t) => t.name)).toEqual(["c"]);
    expect(subProjects([a, b, c]).get("E:\\a")?.map((t) => t.name)).toEqual(["b"]);
    const filtered = filterSections(s, "b", subProjects([a, b, c]));
    expect(filtered.live.map((t) => t.name)).toEqual(["a"]);
  });

  async function inHive() {
    render(<App />);
    await findTile("cinder");
  }

  test("the Hive view draws a sub-project inside its project's tile, not on its own", async () => {
    await inHive();
    await act(async () => {
      await useHive.getState().setParent("E:\\dev\\beacon", "E:\\dev\\cinder");
    });
    const cinder = await findTile("cinder");
    expect(cinder.getAttribute("aria-label")).toContain("holding beacon");
    expect(cinder.querySelector(".tile-sub-name")?.textContent).toBe("beacon");
    expect([...document.querySelectorAll<HTMLElement>(".tile")].some((t) => t.dataset.key === "E:\\dev\\beacon")).toBe(false);
    // The rail lists it under its project, with no pin of its own in its menu.
    const rail = screen.getByRole("navigation", { name: "Projects" });
    const rows = within(rail).getAllByRole("button").map((b) => b.getAttribute("aria-label") ?? "");
    const at = rows.findIndex((label) => label.startsWith("beacon, a sub-project"));
    expect(rows[at - 1]).toMatch(/^cinder/);
    const row = within(rail).getByRole("button", { name: /^beacon, a sub-project/ });
    fireEvent.contextMenu(row);
    const menu = screen.getByRole("menu");
    expect(within(menu).queryByRole("menuitem", { name: /Pin/ })).toBeNull();
    expect(within(menu).getByRole("menuitem", { name: "Move or take out of its project…" })).toBeDefined();
  });

  test("Rename from a tile's menu gives the name, and Use the folder's name takes it back", async () => {
    await inHive();
    fireEvent.contextMenu(await findTile("cinder"));
    fireEvent.click(screen.getByRole("menuitem", { name: "Rename…" }));
    const dialog = screen.getByRole("dialog", { name: "Rename cinder" });
    fireEvent.change(within(dialog).getByRole("textbox", { name: "The project's name" }), { target: { value: "Cinder app" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(useHive.getState().projectDialog).toBeNull());
    expect(fake.calls).toContain("setAlias E:\\dev\\cinder Cinder app");
    expect(useHive.getState().overview?.tiles.find((t) => t.key === "E:\\dev\\cinder")?.name).toBe("Cinder app");
    act(() => useHive.getState().openProjectDialog("rename", "E:\\dev\\cinder"));
    fireEvent.click(screen.getByRole("button", { name: "Use the folder's name, cinder" }));
    await waitFor(() => expect(fake.calls).toContain("setAlias E:\\dev\\cinder null"));
  });

  test("Place lists the projects it can go inside, and a project holding some says why it cannot", async () => {
    await inHive();
    act(() => useHive.getState().openProjectDialog("place", "E:\\dev\\beacon"));
    const dialog = screen.getByRole("dialog", { name: "Place beacon" });
    const places = within(dialog).getByRole("list", { name: "Projects it can go inside" });
    expect(within(places).queryByRole("button", { name: /^beacon/ })).toBeNull();
    fireEvent.click(within(places).getByRole("button", { name: /^cinder/ }));
    await waitFor(() => expect(fake.calls).toContain("setParent E:\\dev\\beacon E:\\dev\\cinder"));
    act(() => useHive.getState().openProjectDialog("place", "E:\\dev\\cinder"));
    expect(screen.getByText(/holds beacon, so it cannot go inside another project/)).toBeDefined();
    act(() => useHive.getState().openProjectDialog("place", "E:\\dev\\beacon"));
    fireEvent.click(screen.getByRole("button", { name: "Take it out of cinder" }));
    await waitFor(() => expect(fake.calls).toContain("setParent E:\\dev\\beacon null"));
  });

  test("its dialogs cover the preview and Esc closes them first", async () => {
    await inHive();
    act(() => useHive.getState().openProjectDialog("rename", "E:\\dev\\cinder"));
    expect(previewCovered(useHive.getState())).toBe(true);
    fireEvent.keyDown(window, { key: "Escape" });
    expect(useHive.getState().projectDialog).toBeNull();
  });
});

describe("item 180: a default model and effort for new sessions", () => {
  test("a new session starts on the defaults, shown as its choices", () => {
    act(() => useHive.setState({ settings: { ...fake.settingsState, defaultModel: "haiku", defaultEffort: "low" } }));
    act(() => useHive.getState().newSession("E:/p", "E:/p"));
    const choices = Object.values(useHive.getState().choices);
    expect(choices).toContainEqual(expect.objectContaining({ model: "haiku", effort: "low" }));
  });

  test("with no defaults a new session's choices are left to the CLI", () => {
    act(() => useHive.setState({ settings: fake.settingsState }));
    act(() => useHive.getState().newSession("E:/p", "E:/p"));
    expect(useHive.getState().choices).toEqual({});
  });

  test("the settings page lists a running session's models and keeps the pick", async () => {
    const models = [
      { value: "default", label: "Default", description: null, resolved: "claude-opus-5-5", efforts: ["low", "high", "max"] },
      { value: "haiku", label: "Haiku", description: null, resolved: "claude-haiku-5-5", efforts: [] },
    ];
    act(() => useHive.setState({ settings: fake.settingsState, live: { s: { info: { models, version: null, commands: [] } } } as never }));
    useHive.setState({ settingsSection: "sessions" });
    render(<SettingsPage />);
    const section = screen.getByRole("region", { name: "New sessions" });
    const [model, effort] = within(section).getAllByRole("combobox") as HTMLSelectElement[];
    expect([...model!.options].map((o) => o.textContent)).toEqual(["The CLI's default", "Default", "Haiku"]);
    fireEvent.change(model!, { target: { value: "default" } });
    await waitFor(() => expect(fake.calls).toContain("setSessionDefaults default null"));
    await waitFor(() => expect([...effort!.options].map((o) => o.value)).toEqual(["", "low", "high", "max"]));
  });

  test("a model kept still shows with no session running", () => {
    act(() => useHive.setState({ settings: { ...fake.settingsState, defaultModel: "claude-opus-5-5" }, live: {} }));
    useHive.setState({ settingsSection: "sessions" });
    render(<SettingsPage />);
    const [model] = within(screen.getByRole("region", { name: "New sessions" })).getAllByRole("combobox") as HTMLSelectElement[];
    expect(model!.value).toBe("claude-opus-5-5");
  });
});

describe("item 178, from the user's check", () => {
  async function inHive() {
    render(<App />);
    await findTile("cinder");
    await act(async () => {
      await useHive.getState().setParent("E:\\dev\\beacon", "E:\\dev\\cinder");
    });
  }

  test("the main project's menu takes a sub-project out", async () => {
    await inHive();
    fireEvent.contextMenu(await findTile("cinder"));
    fireEvent.click(screen.getByRole("menuitem", { name: "Take beacon out" }));
    await waitFor(() => expect(fake.calls).toContain("setParent E:\\dev\\beacon null"));
  });

  test("a sub-project is a chip with its own hex in its project's tile", async () => {
    await inHive();
    const cinder = await findTile("cinder");
    const chip = cinder.querySelector(".tile-sub")!;
    expect(chip.querySelector(".tile-sub-name")?.textContent).toBe("beacon");
    expect(chip.querySelector(".tile-sub-hex")).not.toBeNull();
  });

  test("the rail draws a sub-project's hex smaller, and inset when open", () => {
    expect(rule(chatCss, ".rail-item.sub .rail-hex")).toContain("width: 30px");
    expect(rule(chatCss, ".rail-hex")).toContain("width: 42px");
    expect(rule(chatCss, ".rail.open .rail-item.sub")).toContain("margin-left: 26px");
  });

  test("the group: a project holding sub-projects, or one inside it; none for a project alone", () => {
    const t = (key: string, parent: string | null = null) => ({ key, name: key, parent }) as Tile;
    const tiles = [t("a"), t("b", "a"), t("c", "a"), t("d")];
    expect(groupOf("a", tiles)?.members.map((m) => m.key)).toEqual(["a", "b", "c"]);
    expect(groupOf("b", tiles)?.parent).toBe("a");
    expect(groupOf("d", tiles)).toBeNull();
  });

  test("the tab bar's toggle shows the sub-projects' tabs, which open in their own project, and stay there", async () => {
    await inHive();
    act(() => useHive.getState().openSession("E:\\dev\\cinder", "cinder-s0"));
    const row = await screen.findByRole("tablist", { name: "Sessions in cinder's sub-projects" });
    expect(within(row).queryAllByRole("tab")).toEqual([]);
    fireEvent.click(within(row).getByRole("button", { name: "Show sub-projects (1)" }));
    await waitFor(() => expect(fake.calls).toContain("setSubTabs E:\\dev\\cinder true"));
    const [tab] = await within(row).findAllByRole("tab", { name: /beacon ·/ });
    fireEvent.click(tab!);
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ kind: "session", project: "E:\\dev\\beacon" }));
    const there = await screen.findByRole("tablist", { name: "Sessions in cinder's sub-projects" });
    expect(within(there).getAllByRole("tab").some((b) => b.textContent?.startsWith("cinder ·"))).toBe(true);
    fireEvent.click(within(there).getByRole("button", { name: "Hide cinder and its sub-projects" }));
    await waitFor(() => expect(fake.calls).toContain("setSubTabs E:\\dev\\cinder false"));
  });

  test("a project with no sub-projects has no toggle", async () => {
    render(<App />);
    await findTile("cinder");
    act(() => useHive.getState().openSession("E:\\dev\\atlas", "atlas-s0"));
    await screen.findByRole("tablist", { name: "Sessions in this project" });
    expect(screen.queryByRole("tablist", { name: /sub-projects/ })).toBeNull();
  });
});

describe("7b.19 review", () => {
  test("2 and 9: a resume or a fork passes no model unless one is picked; the CLI keeps the session's", () => {
    expect(targetFor("s", "E:/p", undefined, undefined).model).toBeNull();
    const fork = targetFor("f", "E:/p", { project: "E:/p", cwd: "E:/p", start: { kind: "fork", from: "s" } } as never, undefined);
    expect(fork.model).toBeNull();
    expect(targetFor("s", "E:/p", undefined, { model: "haiku", effort: null, mode: null }).model).toBe("haiku");
  });

  test("3: a sub-project waiting on the user, or live, shows on its project's tile", async () => {
    render(<App />);
    await findTile("cinder");
    await act(async () => {
      await useHive.getState().setParent("E:\\dev\\beacon", "E:\\dev\\cinder");
    });
    act(() => useHive.setState({ waiting: [{ project: "E:\\dev\\beacon", session: "beacon-s0" }] as never }));
    const cinder = await findTile("cinder");
    await waitFor(() => expect(cinder.className).toContain("waiting"));
    expect(cinder.getAttribute("aria-label")).toContain("a sub-project needs your input");
    expect(cinder.textContent).toContain("sub-project needs you");
    expect(cinder.querySelector(".tile-sub")?.className).toContain("waiting");
  });

  test("6: a pin dropped among the pinned skips the sub-project rows under them", () => {
    const group = document.createElement("div");
    group.innerHTML = '<button class="rail-item" data-key="a"></button><button class="rail-item sub" data-key="s"></button><button class="rail-item" data-key="b"></button>';
    expect(pinRows(group).map((el) => el.dataset.key)).toEqual(["a", "b"]);
  });

  test("10: the Explorer button says what went wrong", async () => {
    setIpc({
      ...fake,
      listFolder: async () => ({ entries: [], cut: false }),
      revealInExplorer: async () => Promise.reject(new Error("the folder is gone")),
    } as never);
    render(<FilePane session="s" project="E:/p" root="E:/p" open />);
    fireEvent.click(screen.getByRole("button", { name: "Open the project's folder in Explorer" }));
    await waitFor(() => expect(useHive.getState().error).toMatch(/the folder is gone/));
  });
});
