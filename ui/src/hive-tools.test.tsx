// The user's request of 2026-12-19: Settings lists every MCP tool Hive serves. Since 7b.50 by what
// each is for, in closed groups that say once who is served them; a tool is one line, labelled only
// when it asks, and opens to when it asks, its server and the description the model reads.

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { HiveTools } from "./chrome/HiveTools";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(async () => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  const settings = await fake.settings();
  act(() => useHive.setState({ settings }));
});

afterEach(cleanup);

const tool = (name: string) => screen.queryByRole("listitem", { name: `Tool ${name}` });
const head = (name: RegExp) => screen.getByRole("button", { name });

async function page() {
  render(<HiveTools />);
  await screen.findByRole("region", { name: "Preview pane" });
}

describe("Hive's tools in Settings", () => {
  test("the groups are closed, each with its count and how many ask", async () => {
    await page();
    expect(fake.calls).toContain("toolCatalog");
    expect(screen.getByText("7 tools in 4 groups")).toBeDefined();
    expect(screen.queryAllByRole("listitem")).toHaveLength(0);
    expect(screen.getAllByRole("region").map((r) => r.textContent)).toEqual([
      "Preview pane2 tools · 1 can ask",
      "Notes and links2 tools · 1 asks",
      "CLAUDE.md, skills and agent files2 tools",
      "Agents on other models1 tool · 1 can ask",
    ]);
  });

  test("a group opened says once who gets its tools and when, and labels only a tool that asks", async () => {
    await page();
    fireEvent.click(head(/^Preview pane/));
    const preview = screen.getByRole("region", { name: "Preview pane" });
    expect(preview.textContent).toContain("Project sessions and chats · on while Preview is on in Features.");
    expect(tool("navigate")!.textContent).toBe("navigateOpens a web address in the preview pane.Asks sometimes");
    expect(tool("click")!.textContent).toBe("clickClicks something on the preview page.");
    fireEvent.click(head(/^Agents on other models/));
    expect(screen.getByText("Project sessions · while a model server is set up.")).toBeDefined();
    fireEvent.click(head(/^Preview pane/));
    expect(tool("navigate")).toBeNull();
  });

  test("a tool opened says when it asks, its server and what the model reads; and who gets it only when that differs", async () => {
    await page();
    fireEvent.click(head(/^CLAUDE.md/));
    const highlighted = tool("read_highlighted")!;
    expect(highlighted.textContent).not.toContain("The highlighted text.");
    fireEvent.click(within(highlighted).getByRole("button"));
    expect(highlighted.textContent).toContain("Asks youNever.");
    expect(highlighted.textContent).toContain("Served toProject sessions only.");
    expect(highlighted.textContent).toContain("Serverhive-project");
    expect(highlighted.textContent).toContain("The highlighted text.");
    const skills = tool("list_skills")!;
    fireEvent.click(within(skills).getByRole("button"));
    expect(skills.textContent).not.toContain("Served to");
    fireEvent.click(within(highlighted).getAllByRole("button")[0]!);
    expect(highlighted.textContent).not.toContain("The highlighted text.");
  });

  test("a search and the box for those that ask open what they find; cleared, the groups are as they were", async () => {
    await page();
    const search = screen.getByRole("searchbox", { name: "Search Hive's tools" });
    fireEvent.change(search, { target: { value: "NOTES" } });
    expect(screen.getAllByRole("listitem").map((l) => l.getAttribute("aria-label"))).toEqual(["Tool read_notes", "Tool propose_notes"]);
    const box = screen.getByRole("checkbox", { name: "Only ones that ask me" });
    fireEvent.click(box);
    expect(screen.getAllByRole("listitem").map((l) => l.getAttribute("aria-label"))).toEqual(["Tool propose_notes"]);
    fireEvent.change(search, { target: { value: "nothing like it" } });
    expect(screen.getByText("No tool matches.")).toBeDefined();
    fireEvent.change(search, { target: { value: "" } });
    expect(screen.getAllByRole("listitem")).toHaveLength(3);
    fireEvent.click(box);
    expect(screen.queryAllByRole("listitem")).toHaveLength(0);
  });

  test("a group whose switch is off in Features says so; the others do not", async () => {
    const settings = useHive.getState().settings!;
    act(() => useHive.setState({ settings: { ...settings, features: { ...settings.features, notes: false } } }));
    await page();
    const off = screen.getAllByRole("region").filter((r) => r.textContent!.includes("Off in Features"));
    expect(off.map((r) => r.getAttribute("aria-label"))).toEqual(["Notes and links"]);
    expect(off[0]!.className).toContain("off");
  });
});
