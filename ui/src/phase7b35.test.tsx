// Phase 7b.35: a session's ask to make a phase active, on a card (the user's decision of
// 2026-11-19: update_phase to active asks; other active phases stay active).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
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

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

async function openChat(): Promise<string> {
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await screen.findByRole("region", { name: "Conversation" });
  const view = useHive.getState().view;
  return view.kind === "session" ? view.session : "";
}

describe("a session's ask to make a phase active", () => {
  test("the card names the phase, its open items and what is active now; Accept makes it active", async () => {
    fake.settingsState = { ...fake.settingsState, taskLists: true };
    const user = { kind: "user" as const };
    applyChange(fake.tasksState, ATLAS, { kind: "addPhase", name: "Fixes", status: "active" }, user, 1);
    const next = applyChange(fake.tasksState, ATLAS, { kind: "addPhase", name: "Next", status: "planned" }, user, 1).phases[1]!.id;
    const session = await openChat();
    act(() => void fake.live.propose(session, ATLAS, { kind: "phase", phase: next, name: "Next", open: 2, active: ["Fixes"] }));
    const card = await screen.findByRole("region", { name: "Make the phase Next active?" });
    const facts = within(card).getByLabelText("The phase");
    expect(facts.textContent).toContain("Open items2");
    expect(facts.textContent).toContain("Fixes, which stay active");
    expect(card.textContent).toContain("Only you make a phase active");
    fireEvent.click(within(card).getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith(`answerProposal ${session} `) && c.endsWith(" true"))).toBe(true));
    const phases = fake.tasksState.lists[ATLAS]!.phases;
    expect(phases.find((p) => p.id === next)?.status).toBe("active");
    expect(phases.find((p) => p.name === "Fixes")?.status).toBe("active");
  });

  test("with no phase active the card says none, and Decline changes nothing", async () => {
    fake.settingsState = { ...fake.settingsState, taskLists: true };
    const next = applyChange(fake.tasksState, ATLAS, { kind: "addPhase", name: "Next", status: "planned" }, { kind: "user" }, 1).phases[0]!.id;
    const session = await openChat();
    act(() => void fake.live.propose(session, ATLAS, { kind: "phase", phase: next, name: "Next", open: 0, active: [] }));
    const card = await screen.findByRole("region", { name: "Make the phase Next active?" });
    expect(within(card).getByLabelText("The phase").textContent).toContain("Active nowNone");
    fireEvent.click(within(card).getByRole("button", { name: "Decline" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Make the phase Next active?" })).toBeNull());
    expect(fake.tasksState.lists[ATLAS]!.phases[0]!.status).toBe("planned");
  });
});
