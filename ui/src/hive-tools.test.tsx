// The user's request of 2026-12-19: Settings lists every MCP tool Hive serves, by server, with a
// plain line of what it does, who is served it and when, and whether it asks; each tool's
// description as the model reads it shows behind "Show MCP description for agent", and a tool whose
// Features switch is off says so.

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

const tool = (name: string) => screen.getByRole("listitem", { name: `Tool ${name}` });

describe("Hive's tools in Settings", () => {
  test("lists each server's tools with what each does, who gets it and whether it asks", async () => {
    render(<HiveTools />);
    await screen.findByRole("region", { name: "Tool server hive-preview" });
    expect(fake.calls).toContain("toolCatalog");
    expect(screen.getByText("3 tools on 2 servers")).toBeDefined();
    const start = tool("start_agent");
    expect(start.textContent).toContain("Starts an agent on another model.");
    expect(start.textContent).toContain("Claude sessions, Codex sessions, Antigravity sessions, while a model server is set up.");
    expect(start.textContent).toContain("The first start in a session, on a card.");
    expect(tool("navigate").textContent).toContain("Chats, while Preview is on in Features.");
  });

  test("the model's description shows only when asked for, and hides again", async () => {
    render(<HiveTools />);
    const row = await screen.findByRole("listitem", { name: "Tool read_notes" });
    expect(row.textContent).not.toContain("The user's notes on this project.");
    fireEvent.click(within(row).getByRole("button", { name: "Show MCP description for agent" }));
    expect(row.textContent).toContain("The user's notes on this project.");
    fireEvent.click(within(row).getByRole("button", { name: "Hide MCP description for agent" }));
    expect(row.textContent).not.toContain("The user's notes on this project.");
  });

  test("a tool whose switch is off in Features says so; the others do not", async () => {
    const settings = useHive.getState().settings!;
    act(() => useHive.setState({ settings: { ...settings, features: { ...settings.features, notes: false } } }));
    render(<HiveTools />);
    const notes = await screen.findByRole("listitem", { name: "Tool read_notes" });
    expect(notes.className).toContain("off");
    expect(notes.textContent).toContain("Off: Notes is off in Features");
    expect(tool("navigate").className).not.toContain("off");
    expect(tool("start_agent").textContent).not.toContain("Off:");
  });
});
