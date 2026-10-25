// The chat view (Phase 5a): tool rows, markdown, the right panel, tabs and the rail, against the
// fake backend.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "../App";
import { createFake, type Fake } from "../fake";
import type { Item, ReplyBlock, SessionPage, ToolCall } from "../generated/core";
import { setIpc } from "../ipc";
import { useHive } from "../store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

const source = (offset: number) => ({ offset, len: 10, block: 0 });
const preview = (text: string, offset: number, fullLen = text.length) => ({ text, fullLen, source: source(offset) });

function tool(id: string, name: string, extra: Partial<ToolCall>): ReplyBlock {
  return {
    kind: "tool",
    id,
    name,
    subject: null,
    agent: null,
    background: false,
    job: null,
    jobState: null,
    time: "2026-10-19T10:00:00.000Z",
    input: preview("{}", 1),
    result: null,
    reports: [],
    ...extra,
  };
}

function reply(id: string, pos: number, blocks: ReplyBlock[]): Item {
  return { id, pos, time: null, abandoned: false, body: { kind: "reply", model: "claude-test", apiError: null, blocks } };
}

/** Opens atlas's latest session on a page of exactly `items`. */
async function openWith(items: Item[]) {
  const page: SessionPage = { session: "atlas-s0", items, more: false, complete: true };
  const open = fake.openSession.bind(fake);
  fake.openSession = async (s) => {
    await open(s);
    return page;
  };
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /^atlas,/ }));
  await screen.findByRole("region", { name: "Conversation" });
}

const result = (text: string, extra: Partial<NonNullable<ToolCall["result"]>> = {}): NonNullable<ToolCall["result"]> => ({
  text: preview(text, 500),
  isError: false,
  images: [],
  time: "2026-10-19T10:00:04.200Z",
  detail: null,
  launched: false,
  task: null,
  ...extra,
});

describe("tool rows", () => {
  test("an edit shows its path, its totals and the head of its diff, and fetches the rest once", async () => {
    await openWith([
      reply("reply:e", 0, [
        tool("t1", "Edit", {
          subject: "E:\\dev\\atlas\\core\\src\\stash.rs",
          result: result("updated", {
            detail: { kind: "patch", added: 48, removed: 2, created: false, head: ["@@ -1,2 +1,3 @@", "-old", "+new"], more: 40 },
          }),
        }),
      ]),
    ]);
    const row = (await screen.findByText("core/src/stash.rs")).closest(".tool") as HTMLElement;
    expect(within(row).getByText("+48")).toBeDefined();
    expect(within(row).getByText("−2")).toBeDefined();
    expect(within(row).getByText("+new")).toBeDefined();
    fireEvent.click(within(row).getByRole("button", { name: "… 40 more lines" }));
    expect(await within(row).findByText("+// line 13")).toBeDefined();
    expect(fake.calls.filter((c) => c.startsWith("patch"))).toEqual(["patch atlas-s0 500"]);
    expect(within(row).queryByRole("button", { name: /more lines/ })).toBeNull();
  });

  test("a command's output opens on click and its whole output is fetched when cut", async () => {
    const output = Array.from({ length: 12 }, (_, i) => `line ${i + 1}`).join("\n");
    await openWith([reply("reply:b", 0, [tool("t1", "Bash", { subject: "cargo test", result: result(output) })])]);
    const head = await screen.findByRole("button", { name: /^Bash cargo test/ });
    expect(head.getAttribute("aria-expanded")).toBe("false");
    expect(head.textContent).toContain("4.2s");
    expect(screen.queryByText(/line 1/)).toBeNull();
    fireEvent.click(head);
    expect(screen.getByText(/line 8/)).toBeDefined();
    expect(screen.queryByText(/line 9/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Show all output" }));
    expect(await screen.findByText("payload at 500")).toBeDefined();
  });

  test("a failed tool opens on its own, and a call with no result says so", async () => {
    await openWith([
      reply("reply:f", 0, [
        tool("t1", "Bash", { subject: "false", result: result("exit 1", { isError: true }) }),
        tool("t2", "Bash", { subject: "sleep 9" }),
      ]),
    ]);
    const failed = await screen.findByRole("button", { name: /^Bash false/ });
    expect(failed.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByText("exit 1")).toBeDefined();
    expect(screen.getByRole("button", { name: /^Bash sleep 9/ }).textContent).toContain("no result");
  });

  test("a read and a search say what their results hold", async () => {
    await openWith([
      reply("reply:r", 0, [
        tool("t1", "Read", { subject: "E:\\dev\\atlas\\a.rs", result: result("x", { detail: { kind: "lines", lines: 186, total: 186 } }) }),
        tool("t2", "Grep", { subject: "fn main", result: result("x", { detail: { kind: "matches", files: 6, lines: 23 } }) }),
      ]),
    ]);
    expect(await screen.findByText("186 lines")).toBeDefined();
    expect(screen.getByText("23 matches · 6 files")).toBeDefined();
  });

  test("a subagent and a background shell show as side jobs", async () => {
    await openWith([
      reply("reply:j", 0, [
        tool("t1", "Agent", { subject: "map callers", agent: "Explore", job: "agent", jobState: "done", result: result("found") }),
        tool("t2", "Bash", { subject: "cargo test --watch", background: true, job: "shell", jobState: "started" }),
      ]),
    ]);
    const conversation = await screen.findByRole("region", { name: "Conversation" });
    const agent = (await within(conversation).findByText("Explore")).closest(".job-row") as HTMLElement;
    expect(agent.textContent).toContain("map callers");
    expect(agent.textContent).toContain("done · 4.2s");
    const shell = screen.getByText("a background shell").closest(".job-row") as HTMLElement;
    expect(shell.textContent).toContain("cargo test --watch");
  });

  test("an opened row stays open when its session is shown again", async () => {
    await openWith([reply("reply:b", 0, [tool("t1", "Bash", { subject: "ls", result: result("file.txt") })])]);
    fireEvent.click(await screen.findByRole("button", { name: /^Bash ls/ }));
    fireEvent.keyDown(window, { key: "Escape" });
    fireEvent.click(await screen.findByRole("button", { name: /^atlas,/ }));
    expect((await screen.findByRole("button", { name: /^Bash ls/ })).getAttribute("aria-expanded")).toBe("true");
  });
});

describe("reply text", () => {
  test("markdown renders, code is highlighted, and raw HTML stays text", async () => {
    await openWith([
      reply("reply:m", 0, [
        { kind: "text", text: "Some **bold** text and <b>tags</b>.\n\n```rust\nfn main() {}\n```" },
      ]),
    ]);
    expect((await screen.findByText("bold")).tagName).toBe("STRONG");
    expect(screen.getByText(/<b>tags<\/b>/)).toBeDefined();
    const block = document.querySelector(".code-block") as HTMLElement;
    expect(within(block).getByText("rust")).toBeDefined();
    expect(block.querySelector(".hljs-keyword")?.textContent).toBe("fn");
  });

  test("a link opens through the shell, and an image is a link, never fetched", async () => {
    await openWith([
      reply("reply:l", 0, [{ kind: "text", text: "See [the docs](http://localhost/docs/serde) and ![a chart](http://localhost/chart.png)." }]),
    ]);
    fireEvent.click(await screen.findByRole("link", { name: "the docs" }));
    fireEvent.click(screen.getByRole("link", { name: "a chart" }));
    expect(fake.calls.filter((c) => c.startsWith("openLink"))).toEqual([
      "openLink http://localhost/docs/serde",
      "openLink http://localhost/chart.png",
    ]);
    expect(document.querySelector("img")).toBeNull();
  });

  test("thinking is closed until opened, and a model fallback says which model went on", async () => {
    await openWith([
      reply("reply:t", 0, [
        { kind: "thinking", text: "weighing it" },
        { kind: "fallback", from: "claude-fable-5", to: "claude-opus-4-8" },
      ]),
    ]);
    expect(await screen.findByText(/went on with claude-opus-4-8 after claude-fable-5/)).toBeDefined();
    expect(screen.queryByText("weighing it")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Thinking" }));
    expect(screen.getByText("weighing it")).toBeDefined();
  });
});

describe("notices", () => {
  test("a stopped turn reads as a notice, not as a prompt", async () => {
    await openWith([
      {
        id: "line:i1",
        pos: 0,
        time: null,
        abandoned: false,
        body: { kind: "notice", subtype: "interrupt", level: null, text: "Request interrupted by user for tool use", count: 1 },
      },
    ]);
    expect(await screen.findByText("You stopped this turn during a tool call.")).toBeDefined();
    expect(screen.queryByText(/Request interrupted/)).toBeNull();
  });
});

describe("around the conversation", () => {
  test("the right panel shows the session's facts", async () => {
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: /^atlas,/ }));
    const panel = await screen.findByRole("complementary", { name: "This session" });
    await waitFor(() => expect(within(panel).getByText("41k tokens")).toBeDefined());
    expect(within(panel).getByText("claude-opus-5-5")).toBeDefined();
    expect(within(panel).getByText("main")).toBeDefined();
    expect(within(panel).getByText("core/src/bindings/stash.rs")).toBeDefined();
    expect(within(panel).getAllByText("Explore").length).toBeGreaterThan(0);
    expect(fake.calls.filter((c) => c.startsWith("facts"))).toEqual(["facts atlas-s0"]);
  });

  test("past six sessions the rest sit behind +N older, and the one showing is always a tab", async () => {
    const tile = fake.state.tiles[0]!;
    tile.sessions = Array.from({ length: 9 }, (_, s) => ({
      id: `atlas-s${s}`,
      title: `atlas session ${s + 1}`,
      lastPrompt: null,
      modifiedMs: Date.now() - s * 60_000,
      live: "notLive" as const,
    }));
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: /^atlas,/ }));
    const tabs = await screen.findByRole("tablist", { name: "Sessions in this project" });
    expect(within(tabs).getAllByRole("tab")).toHaveLength(6);
    fireEvent.click(screen.getByRole("button", { name: "+3 older" }));
    fireEvent.click(within(screen.getByRole("menu", { name: "Older sessions" })).getByRole("menuitem", { name: /atlas session 9/ }));
    const now = within(screen.getByRole("tablist", { name: "Sessions in this project" }));
    expect(now.getByRole("tab", { name: /atlas session 9/ }).getAttribute("aria-selected")).toBe("true");
    expect(now.getAllByRole("tab")).toHaveLength(6);
  });

  test("the rail opens another project's latest session", async () => {
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: /^atlas,/ }));
    const rail = await screen.findByRole("navigation", { name: "Projects" });
    expect(within(rail).getByRole("button", { name: "atlas (current project), 1 live" })).toBeDefined();
    act(() => fireEvent.click(within(rail).getByRole("button", { name: "beacon, 1 live" })));
    expect(await within(rail).findByRole("button", { name: "beacon (current project), 1 live" })).toBeDefined();
    expect(useHive.getState().view).toEqual({ kind: "session", project: "E:\\dev\\beacon", session: "beacon-s0" });
  });
});
