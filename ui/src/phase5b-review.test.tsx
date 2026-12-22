// Phase 5b code review: the live chat UI's findings.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { LiveState } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

const tile = findTile;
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
    textSeq: 0,
    process: { kind: "asleep" },
    turn: { kind: "idle" },
    model: null,
    typedModel: null,
    mode: null,
    effort: null,
    cards: [],
    decisions: [],
    sent: [],
    spendUsd: 0,
    local: null,
    agentCards: [],
    agents: [],
    agentOf: null,
    turns: 0,
    jobs: [],
    foreground: [],
    overlay: null,
    notice: null,
    info: null,
    refused: null,
    sites: [],
    proposals: [], elicitations: [],
    ...patch,
  };
}

describe("phase 5b review", () => {
  test("R2: a resume the engine refused gives the message back", async () => {
    const session = await openCinder();
    // The engine answers the send, and its live check refuses: no process ever ran the message.
    fake.send = () => Promise.resolve();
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
    fake.send = () => Promise.resolve();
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
    act(() => fake.live.emitState(refusedState(session, { revision: 920, process: { kind: "live", pid: 7, sinceMs: 0 } })));
    // Later the process ends, and a focus's pre-warm is refused.
    act(() =>
      fake.live.emitState(refusedState(session, { revision: 921, notice: "Live status is unknown.", refused: { kind: "unknown" } })),
    );
    await screen.findByRole("button", { name: "Resume anyway" });
    expect(message().value).toBe("");
  });

  test("T5: a side job's row says what the task lines know once its process is gone", async () => {
    const session = await openCinder();
    const items = useHive.getState().sessions[session]!.items;
    const job = items.find((i) => i.body.kind === "reply" && i.body.blocks.some((b) => b.kind === "tool" && b.job !== null))!;
    if (job.body.kind !== "reply") throw new Error("not a reply");
    const call = job.body.blocks.find((b) => b.kind === "tool" && b.job !== null)!;
    if (call.kind !== "tool") throw new Error("not a tool");
    // The transcript has no end for it: its process ended before the notification was written.
    const started = { ...job, body: { ...job.body, blocks: job.body.blocks.map((b) => (b === call ? { ...call, jobState: "started" } : b)) } };
    act(() => {
      useHive.setState({
        sessions: { ...useHive.getState().sessions, [session]: { ...useHive.getState().sessions[session]!, items: items.map((i) => (i === job ? started : i)) } },
      });
      fake.live.emitState(
        refusedState(session, {
          revision: 930,
          jobs: [{ taskId: "t1", toolUseId: call.id, kind: "agent", description: null, state: "stopped", startedMs: 0, endedMs: 1 }],
        }),
      );
    });
    const rows = await screen.findAllByText(/as a side job/);
    const row = rows.map((r) => r.closest(".job-row")!).find((r) => r.textContent?.includes("stopped"));
    expect(row).toBeDefined();
  });

  test("item 126: a side job the history never saw end reads stopped once no process runs the session", async () => {
    const session = await openCinder();
    const items = useHive.getState().sessions[session]!.items;
    const job = items.find((i) => i.body.kind === "reply" && i.body.blocks.some((b) => b.kind === "tool" && b.job !== null))!;
    if (job.body.kind !== "reply") throw new Error("not a reply");
    const call = job.body.blocks.find((b) => b.kind === "tool" && b.job !== null)!;
    if (call.kind !== "tool") throw new Error("not a tool");
    const started = { ...job, body: { ...job.body, blocks: job.body.blocks.map((b) => (b === call ? { ...call, jobState: "started", result: null } : b)) } };
    const stateOfRow = async () => {
      const rows = await screen.findAllByText(/as a side job/);
      return rows.map((r) => r.closest(".job-row")!).find((r) => r.textContent?.includes(call.subject ?? ""))?.querySelector(".job-state")?.textContent;
    };
    // No process: stopped, with nothing from the task lines to say so.
    act(() => {
      useHive.setState({
        sessions: { ...useHive.getState().sessions, [session]: { ...useHive.getState().sessions[session]!, items: items.map((i) => (i === job ? started : i)) } },
      });
    });
    expect(useHive.getState().live[session]?.process.kind ?? "none").not.toBe("live");
    expect(await stateOfRow()).toBe("stopped");
    // A process up: it may still be running.
    act(() => fake.live.emitState(refusedState(session, { revision: 931, process: { kind: "live", pid: 1, sinceMs: 0 } })));
    await waitFor(async () => expect(await stateOfRow()).toBe("started"));
  });
});
