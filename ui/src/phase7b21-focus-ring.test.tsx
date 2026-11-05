// Phase 7b.21 item 209: a session's ring in the Focus view shows its subagents only. Skills, a
// forked one included, and background shells leave the ring (the user, 2026-11-05: with dozens of
// shells it said little); the details panel still lists every side job.

import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();

beforeEach(() => {
  useHive.setState(initial, true);
  setIpc(createFake({ now: Date.now() }));
});

afterEach(cleanup);

const core = (name: string) => screen.findByRole("button", { name: new RegExp(`^${name},`) });

async function focus(project: string) {
  render(<App />);
  fireEvent.keyDown(await findTile(project), { key: "f" });
  await core(`${project} session 1`);
}

function ring(name: string): string[] {
  const cluster = screen.getByRole("button", { name: new RegExp(`^${name},`) }).closest(".cluster")!;
  return [...cluster.querySelectorAll(".ring-hex")].map((h) => `${h.className.replace(/ring-hex | hex/g, "")}:${h.getAttribute("title")}`);
}

describe("item 209: the Focus ring shows subagents only", () => {
  test("a skill and a shell beside a subagent leave the ring, and the count is of subagents", async () => {
    await focus("ember");
    // The fake's s0: a skill, a done subagent and a background shell.
    expect(ring("ember session 1")).toEqual(["done:Explore · done · 1m", ...Array(5).fill("open:Open slot")]);
    expect(within(await core("ember session 1")).getByText("1 subagent")).toBeDefined();
    expect(screen.getByRole("button", { name: /^ember session 1, .*, 1 subagent\./ })).toBeDefined();
  });

  test("a session with only a skill has an empty ring", async () => {
    await focus("ember");
    expect(ring("ember session 4")).toEqual(Array(6).fill("open:Open slot"));
    expect(within(await core("ember session 4")).getByText("no subagents")).toBeDefined();
  });

  test("past six, +N counts the subagents left out, not the skill", async () => {
    await focus("ember");
    // The fake's s4: a failed skill and seven subagents.
    const five = ring("ember session 5");
    expect(five.slice(0, 5).every((h) => h.startsWith("done:general-purpose"))).toBe(true);
    expect(five[5]).toBe("more:2 more subagents; the panel lists every side job");
    expect(within(await core("ember session 5")).getByText("7 subagents")).toBeDefined();
  });

  test("the details panel still lists every side job", async () => {
    await focus("ember");
    fireEvent.click(await core("ember session 1"));
    const panel = screen.getByRole("complementary", { name: "Selected session" });
    expect(within(panel).getByRole("heading", { name: "Side jobs · 3" })).toBeDefined();
  });
});
