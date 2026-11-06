// Phase 7b.21's code review, the UI's findings: 1, a folded group hid a live or waiting project
// with no sign on its heading; 5, a pinned project dropped on a group's heading went into the group
// (nothing visible changed) instead of moving among the pins; 6, a second new agent of the same name
// replaced the first's unsaved text; 8, front matter was read off any Markdown, a chat reply's too.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { Markdown } from "./chat/Markdown";
import { SourceFile } from "./chat/FilePane";
import { forgetAgentsAway } from "./chrome/Agents";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  forgetAgentsAway();
  fake = createFake({ now: Date.now(), projects: 6 });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const keyOf = (name: string) => fake.state.tiles.find((t) => t.name === name)!.key;

async function openRail() {
  render(<App />);
  const nav = await screen.findByRole("navigation", { name: "Projects" });
  fireEvent.click(within(nav).getByRole("button", { name: "Show project names" }));
  return nav;
}

describe("review finding 1: a folded group's heading", () => {
  test("says a project in it is live, folded or not", async () => {
    // beacon has a process up in the demo.
    fake.state.groups = [{ id: "g1", name: "Week", members: [keyOf("beacon")] }];
    fake.state.folded = ["g1"];
    const nav = await openRail();
    const head = within(nav).getByRole("button", { name: /^Week, 1 project/ });
    expect(head.getAttribute("aria-label")).toBe("Week, 1 project, 1 live");
    expect(head.querySelector(".rail-mark")).not.toBeNull();
  });
});

describe("review finding 5: a pinned project dragged over a group's heading", () => {
  test("moves among the pins, and goes into no group", async () => {
    fake.state.groups = [{ id: "g1", name: "Week", members: [] }];
    await fake.setPinned(keyOf("cinder"), true);
    await fake.setPinned("g1", true);
    await fake.setPinned(keyOf("delta-api"), true);
    const nav = await openRail();
    const pinned = within(nav).getByRole("group", { name: "Pinned" });
    const head = within(pinned).getByRole("button", { name: /^Week, 0 projects/ });
    const rect = (top: number) => ({ top, bottom: top + 20, left: 0, right: 200, width: 200, height: 20, x: 0, y: top, toJSON: () => ({}) });
    vi.spyOn(head, "getBoundingClientRect").mockReturnValue(rect(100));
    const cinder = within(pinned).getByRole("button", { name: /^cinder/ });
    vi.spyOn(cinder, "getBoundingClientRect").mockReturnValue(rect(60));
    vi.spyOn(within(pinned).getByRole("button", { name: /^delta-api/ }), "getBoundingClientRect").mockReturnValue(rect(140));
    fireEvent.pointerDown(cinder, { button: 0, pointerId: 4, clientY: 70 });
    fireEvent.pointerMove(cinder, { pointerId: 4, clientY: 112 });
    expect(head.className).not.toContain("drop-into");
    fireEvent.pointerUp(cinder, { pointerId: 4, clientY: 112 });
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith(`movePin ${keyOf("cinder")}`))).toBe(true));
    expect(fake.calls.filter((c) => c.startsWith("setGroup"))).toEqual([]);
  });
});

describe("review finding 6: a new agent's name", () => {
  test("taken by a new agent not yet saved is refused, and its text stays", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByRole("region", { name: "Conversation" });
    fireEvent.click(screen.getByRole("button", { name: /^Agent Instructions/ }));
    fireEvent.click(await screen.findByRole("tab", { name: "Agents" }));
    const pane = await screen.findByRole("region", { name: /^Agents for / });
    const make = (name: string) => {
      if (!within(pane).queryByRole("form", { name: "New agent" })) fireEvent.click(within(pane).getByRole("button", { name: "New agent" }));
      const form = within(pane).getByRole("form", { name: "New agent" });
      fireEvent.change(within(form).getByRole("textbox", { name: "Name" }), { target: { value: name } });
      fireEvent.click(within(form).getByRole("button", { name: "Make" }));
    };
    make("test-writer");
    fireEvent.change(within(pane).getByRole("textbox", { name: "The agent test-writer" }), { target: { value: "Typed, not saved.\n" } });
    make("test-writer");
    expect(within(pane).getByText("There is already an agent test-writer there.")).toBeDefined();
    expect((within(pane).getByRole("textbox", { name: "The agent test-writer" }) as HTMLTextAreaElement).value).toBe("Typed, not saved.\n");
  });
});

describe("review finding 8: front matter", () => {
  const reply = "---\nSummary: the build passed\n---\nDetails follow.";

  test("is not read off a chat reply", () => {
    const { container } = render(<Markdown text={reply} />);
    expect(container.querySelector("pre.front-matter")).toBeNull();
  });

  test("is read off a file that has it, when asked", () => {
    const { container } = render(<Markdown text={reply} frontMatter />);
    expect(container.querySelector("pre.front-matter")?.textContent).toBe("---\nSummary: the build passed\n---");
  });
});

// The re-review of the fixes: making front matter opt-in left out the file pane, whose Formatted
// view is a file's, and a wiki page an Edit or Write in the inspector shows.
describe("re-review: the file pane's Formatted view", () => {
  test("shows a SKILL.md's front matter as its text, not a heading", async () => {
    fake.readFile = async () => ({ text: "---\nname: style\ndescription: Keep it plain.\n---\n\n# Style\n", fullLen: 48, binary: false, version: null });
    const { container } = render(<SourceFile root="E:/p" path="SKILL.md" />);
    await waitFor(() => expect(container.querySelector("pre.front-matter")?.textContent).toBe("---\nname: style\ndescription: Keep it plain.\n---"));
    expect(container.querySelector("h2")).toBeNull();
  });
});

describe("re-review: a group heading's pulse", () => {
  test("counts a busy sub-project, as its live count does", async () => {
    // atlas, busy in the demo, shown as delta-api's sub-project, delta-api in a group.
    const atlas = fake.state.tiles.find((t) => t.name === "atlas")!;
    atlas.parent = keyOf("delta-api");
    fake.state.groups = [{ id: "g1", name: "Week", members: [keyOf("delta-api")] }];
    const nav = await openRail();
    const head = within(nav).getByRole("button", { name: /^Week, 1 project, 1 live/ });
    expect(head.querySelector(".rail-mark.pulse")).not.toBeNull();
  });
});
