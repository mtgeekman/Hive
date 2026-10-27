// Phase 7b.3, the tool calls table's filter bar and failures (enhancement
// tool-calls-filter-and-failures): a visible bar chooses a tool (as clicking its name in the
// totals does), shows only the calls that failed, and searches the commands and the errors; a
// failed call's row shows its error's first line, so the cause can be found without opening each.

import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { CallRecord } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

const at = (s: number) => new Date(Date.UTC(2026, 9, 24, 10, 0, s)).toISOString();

function record(id: string, name: string, subject: string, s: number, error: string | null = null): CallRecord {
  return {
    id,
    name,
    subject,
    item: `reply:${id}`,
    started: at(s),
    ended: at(s + 1),
    failed: error !== null,
    error,
    job: null,
    inputBytes: 10,
    outputBytes: 20,
  };
}

const RECORDS = [
  record("t1", "Bash", "cargo test -p core", 0, "Exit code 101"),
  record("t2", "Read", "src/a.rs", 2),
  record("t3", "Bash", "ls", 4),
  record("t4", "Grep", "fn lanes", 6, "rg: src/missing: No such file"),
];

async function table() {
  fake = createFake({ now: Date.now() });
  fake.toolCalls = async () => structuredClone(RECORDS);
  setIpc(fake);
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
  fireEvent.click(screen.getByRole("button", { name: "Tool calls as a table" }));
  return screen.findByRole("table", { name: "Calls" });
}

/** The listed calls' subjects, newest first. */
const listed = (list: HTMLElement) =>
  within(list)
    .getAllByRole("row")
    .slice(1)
    .map((row) => row.querySelector(".calls-subject")?.textContent);

describe("the calls table's filter bar", () => {
  test("chooses a tool, and clicking a tool's name in the totals chooses it too", async () => {
    const list = await table();
    expect(listed(list)).toEqual(["fn lanes", "ls", "src/a.rs", "cargo test -p core"]);
    const tool = screen.getByRole("combobox", { name: "Tool" }) as HTMLSelectElement;
    fireEvent.change(tool, { target: { value: "Read" } });
    expect(listed(list)).toEqual(["src/a.rs"]);
    fireEvent.click(within(screen.getByRole("table", { name: "Calls per tool" })).getByRole("button", { name: "Bash" }));
    expect(tool.value).toBe("Bash");
    expect(listed(list)).toEqual(["ls", "cargo test -p core"]);
    fireEvent.change(tool, { target: { value: "" } });
    expect(listed(list)).toHaveLength(4);
  });

  test("shows only the calls that failed, of every tool", async () => {
    const list = await table();
    fireEvent.click(screen.getByRole("checkbox", { name: "Failed only" }));
    expect(listed(list)).toEqual(["fn lanes", "cargo test -p core"]);
    expect(screen.getByText("2 calls that failed, the newest first")).toBeDefined();
  });

  test("searches the commands and the errors", async () => {
    const list = await table();
    const search = screen.getByRole("searchbox", { name: "Search the calls" });
    fireEvent.change(search, { target: { value: "CARGO" } });
    expect(listed(list)).toEqual(["cargo test -p core"]);
    fireEvent.change(search, { target: { value: "no such file" } });
    expect(listed(list)).toEqual(["fn lanes"]);
  });

  test("a failed call's row shows its error's first line", async () => {
    const list = await table();
    const row = within(list).getByText("cargo test -p core").closest("tr") as HTMLElement;
    expect(within(row).getByText("Exit code 101")).toBeDefined();
    const ok = within(list).getByText("ls").closest("tr") as HTMLElement;
    expect(ok.querySelector(".calls-error")).toBeNull();
  });
});
