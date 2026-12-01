// Phase 7b.44: the page's memory since the early scan, and the user's own items.

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { CleanupDialog } from "./chrome/Cleanup";
import { createFake, type Fake } from "./fake";
import type { SessionSummary } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
const PROJECT = "E:/p";

let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake();
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("Clean up sessions: Pick all", () => {
  const DAY = 24 * 60 * 60 * 1000;
  const NOW = 1_800_000_000_000;
  const session = (id: string, days: number, live = "notLive", engine = "claude") =>
    ({ id, title: id, lastPrompt: null, modifiedMs: NOW - days * DAY, live, engine }) as SessionSummary;
  const SESSIONS = [
    session("new", 1),
    session("month", 40),
    session("year", 400),
    session("live-old", 400, "idle"),
    session("unknown-old", 400, "unknown"),
    session("codex-old", 400, "notLive", "codex"),
  ];

  function open(only: string | null) {
    vi.spyOn(Date, "now").mockReturnValue(NOW);
    act(() => useHive.setState({ cleanup: { project: PROJECT, session: only } }));
    render(<CleanupDialog project={PROJECT} sessions={SESSIONS} />);
    return screen.getByRole("dialog", { name: "Clean up sessions" });
  }
  const pressed = (dialog: HTMLElement) =>
    within(dialog)
      .getAllByRole("button", { name: /^\d+ days$/ })
      .filter((b) => b.getAttribute("aria-pressed") === "true")
      .map((b) => b.textContent);
  const checked = (dialog: HTMLElement) => (within(dialog).getAllByRole("checkbox") as HTMLInputElement[]).map((b) => b.checked);

  test("Pick all picks every session that can go, the new ones too, and sends them", async () => {
    const dialog = open(null);
    fireEvent.click(within(dialog).getByRole("button", { name: "Pick all" }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Move 3 to the Recycle Bin" }));
    await vi.waitFor(() => expect(fake.calls).toContain(`deleteSessions ${PROJECT} new month year`));
  });

  test("a live session, one of unknown state and a Codex session stay out of Pick all", () => {
    const dialog = open(null);
    fireEvent.click(within(dialog).getByRole("button", { name: "Pick all" }));
    // Codex's session is not listed at all: five boxes, the last two unpicked.
    expect(checked(dialog)).toEqual([true, true, true, false, false]);
    expect(within(dialog).queryByText("codex-old")).toBeNull();
  });

  test("the pressed age says what is picked: none after Pick all, Pick none or for one session", () => {
    const dialog = open(null);
    expect(pressed(dialog)).toEqual(["30 days"]);
    fireEvent.click(within(dialog).getByRole("button", { name: "Pick all" }));
    expect(pressed(dialog)).toEqual([]);
    fireEvent.click(within(dialog).getByRole("button", { name: "90 days" }));
    expect(pressed(dialog)).toEqual(["90 days"]);
    expect(checked(dialog)).toEqual([false, false, true, false, false]);
    fireEvent.click(within(dialog).getByRole("button", { name: "Pick none" }));
    expect(pressed(dialog)).toEqual([]);
    expect(checked(dialog)).toEqual([false, false, false, false, false]);
    // A tick by hand makes the pick no age's either (7b.44 review).
    fireEvent.click(within(dialog).getByRole("button", { name: "30 days" }));
    expect(pressed(dialog)).toEqual(["30 days"]);
    fireEvent.click(within(dialog).getAllByRole("checkbox")[0]!);
    expect(pressed(dialog)).toEqual([]);
    expect(checked(dialog)).toEqual([true, true, true, false, false]);
    cleanup();
    expect(pressed(open("new"))).toEqual([]);
  });
});
