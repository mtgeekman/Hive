// Phase 5b code review: the live chat UI's findings.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { LiveState } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

const tile = (name: string) => screen.findByRole("button", { name: new RegExp(`^${name},`) });
const message = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;

async function openCinder() {
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  render(<App />);
  fireEvent.click(await tile("cinder"));
  await screen.findByText("Reply 119");
  return "cinder-s0";
}

function refusedState(session: string, patch: Partial<LiveState>): LiveState {
  return {
    session,
    revision: 900,
    process: { kind: "asleep" },
    turn: { kind: "idle" },
    model: null,
    mode: null,
    cards: [],
    decisions: [],
    sent: [],
    spendUsd: 0,
    turns: 0,
    jobs: [],
    overlay: null,
    notice: null,
    info: null,
    refused: null,
    ...patch,
  };
}

describe("phase 5b review", () => {
  test("R2: a resume the engine refused gives the message back", async () => {
    const session = await openCinder();
    fireEvent.change(message(), { target: { value: "carry on with the stash work" } });
    fireEvent.keyDown(message(), { key: "Enter" });
    await waitFor(() => expect(message().value).toBe(""));
    act(() =>
      fake.live.emitState(
        refusedState(session, {
          notice: "This session is live in another window, so Hive did not resume it. Fork it to go on in Hive.",
          refused: { kind: "elsewhere" },
        }),
      ),
    );
    await waitFor(() => expect(message().value).toBe("carry on with the stash work"));
  });

  test("R7: Resume anyway follows the refusal's kind, whatever its notice says", async () => {
    const session = await openCinder();
    fireEvent.change(message(), { target: { value: "go on" } });
    fireEvent.keyDown(message(), { key: "Enter" });
    await waitFor(() => expect(message().value).toBe(""));
    act(() =>
      fake.live.emitState(refusedState(session, { notice: "Hive could not tell where this session runs.", refused: { kind: "unknown" } })),
    );
    expect(await screen.findByRole("button", { name: "Resume anyway" })).toBeDefined();
    await waitFor(() => expect(message().value).toBe("go on"));
    // A refusal of another kind offers no Resume anyway.
    act(() =>
      fake.live.emitState(
        refusedState(session, { revision: 901, notice: "Live status is unknown, but this is not that.", refused: { kind: "elsewhere" } }),
      ),
    );
    await waitFor(() => expect(screen.queryByRole("button", { name: "Resume anyway" })).toBeNull());
  });

  test("T2: a mode chosen while the process starts reaches the engine", async () => {
    const session = await openCinder();
    act(() => fake.live.emitState(refusedState(session, { revision: 910, process: { kind: "starting" } })));
    fireEvent.change(screen.getByRole("combobox", { name: "Permission mode" }), { target: { value: "plan" } });
    await waitFor(() => expect(fake.calls.filter((c) => c.startsWith("setMode"))).toEqual([`setMode ${session} plan`]));
  });

  test("T3: a message that reached a process does not come back on a later refusal", async () => {
    const session = await openCinder();
    fireEvent.change(message(), { target: { value: "already sent" } });
    fireEvent.keyDown(message(), { key: "Enter" });
    await waitFor(() => expect(message().value).toBe(""));
    act(() => fake.live.emitState(refusedState(session, { revision: 920, process: { kind: "live", pid: 7 } })));
    // Later the process ends, and a focus's pre-warm is refused.
    act(() =>
      fake.live.emitState(refusedState(session, { revision: 921, notice: "Live status is unknown.", refused: { kind: "unknown" } })),
    );
    await screen.findByRole("button", { name: "Resume anyway" });
    expect(message().value).toBe("");
  });
});
