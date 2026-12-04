// Phase 7b.45 in the UI.

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { applyChange } from "./tasks/lists";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const ATLAS = "E:\\dev\\atlas";
const user = { kind: "user" as const };

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  fake.settingsState = { ...fake.settingsState, taskLists: true };
});

afterEach(cleanup);

function phase(name: string, status: "active" | "planned" | "done") {
  return applyChange(fake.tasksState, ATLAS, { kind: "addPhase", name, status }, user, 1).phases.at(-1)!.id;
}

function item(phase: string, title: string, status: "planned" | "done" = "planned") {
  applyChange(fake.tasksState, ATLAS, { kind: "addTask", phase, title, status }, user, 1);
}

describe("7b.45: the Tasks button counts phases and tasks (the user's choice B, 2026-12-04)", () => {
  test("the phases holding open tasks, active or not, and those tasks", async () => {
    const a = phase("A", "active");
    item(a, "one");
    item(a, "two");
    const b = phase("B", "planned");
    item(b, "three");
    const c = phase("C", "done");
    item(c, "finished", "done");
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await screen.findByRole("region", { name: "Conversation" });
    const button = await screen.findByRole("button", { name: /^Tasks/ });
    await waitFor(() => expect(button.textContent).toBe("Tasks p2 t3"));
    expect(screen.getByLabelText("2 phases and 3 tasks open")).toBeDefined();
  });
});
