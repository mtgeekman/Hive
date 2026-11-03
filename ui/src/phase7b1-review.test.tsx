// Phase 7b.1 review findings in the UI: a picker's first entry taken as a choice (RV2), a shell's
// output trimmed with no note (RV7) or read from its start once its file appeared (RV8), a sheet
// left open after its session left the view (RV9), and a typed /effort lost at the next start
// (RV10); from the re-review, a level just picked replaced by a stale one (RR2). (RR1, a level
// never read again after a read timed out, went with the automatic read: decided 2026-10-23.)

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { TaskOutput } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile, markRunning } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

/** Opens cinder's newest session, which no process runs. */
async function openCinder(prepare?: (fake: Fake) => void) {
  fake = createFake({ now: Date.now() });
  prepare?.(fake);
  setIpc(fake);
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
  return "cinder-s0";
}

const warm = (session: string) =>
  act(() => void fake.live.warm({ session, cwd: "E:\\dev\\cinder", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));

describe("RV2: a picker's first entry is no choice", () => {
  test("asleep, it clears the effort and the model chosen, so neither goes with the next start", async () => {
    const session = await openCinder();
    const effort = screen.getByRole("combobox", { name: "Effort" });
    fireEvent.change(effort, { target: { value: "low" } });
    fireEvent.change(effort, { target: { value: "" } });
    act(() => useHive.getState().setModel(session, "opus"));
    act(() => useHive.getState().setModel(session, ""));
    expect(useHive.getState().choices[session]).toMatchObject({ effort: null, model: null });
  });

  test("running, it tells the process nothing", async () => {
    const session = await openCinder();
    warm(session);
    await waitFor(() => expect(useHive.getState().live[session]?.process.kind).toBe("live"));
    act(() => useHive.getState().setEffort(session, ""));
    act(() => useHive.getState().setModel(session, ""));
    expect(fake.calls.filter((c) => c.startsWith("setEffort") || c.startsWith("setModel"))).toEqual([]);
  });
});

/** The fake's shell task output, answered by `answer` and recorded by where each read began. */
function shell(answer: (from: number | null) => TaskOutput, froms: (number | null)[]) {
  return (f: Fake) => {
    f.taskOutput = async (_session, _task, from) => {
      froms.push(from);
      return answer(from);
    };
  };
}

async function openShell() {
  markRunning("cinder-s0");
  // Its row in the conversation opens it; the panel lists no shells (item 173).
  const job = await waitFor(() => {
    const found = useHive.getState().facts["cinder-s0"]?.jobs.find((j) => j.kind === "shell");
    expect(found).toBeDefined();
    return found!;
  });
  act(() => useHive.getState().openSheet({ session: "cinder-s0", kind: "job", job }));
  return screen.findByRole("region", { name: /^background shell / });
}

describe("a shell's output", () => {
  test("RV7: output trimmed as it grows says its start is not shown", async () => {
    const froms: (number | null)[] = [];
    const line = (c: string, n: number) => `${c.repeat(n)}\n`;
    await openCinder(
      shell((from) => {
        const text = from === null ? line("a", 150_000) : line("b", 100_000);
        const start = from ?? 0;
        return { text, from: start, to: start + text.length, cut: false };
      }, froms),
    );
    const sheet = await openShell();
    await waitFor(() => expect(froms.length).toBeGreaterThan(1), { timeout: 3000 });
    expect(await within(sheet).findByText("The start of the output is not shown.")).toBeDefined();
  });

  test("RV8: a file that did not exist yet is read from its end once it does", async () => {
    const froms: (number | null)[] = [];
    await openCinder(shell((from) => ({ text: "", from: from ?? 0, to: 0, cut: false }), froms));
    await openShell();
    await waitFor(() => expect(froms.length).toBeGreaterThan(1), { timeout: 3000 });
    expect(froms.slice(0, 2)).toEqual([null, null]);
  });
});

describe("RV9: a sheet belongs to its session in view", () => {
  test("leaving the session closes it, so coming back shows the conversation", async () => {
    await openCinder();
    fireEvent.click(await screen.findByRole("button", { name: /: see its edits$/ }));
    await screen.findByRole("region", { name: /^Edits to / });
    fireEvent.click(screen.getByRole("button", { name: /Back to the hive/ }));
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    expect(screen.queryByRole("region", { name: /^Edits to / })).toBeNull();
    expect(useHive.getState().sheet).toBeNull();
  });

  test("another tab closes it too, so the first tab comes back without it", async () => {
    await openCinder();
    fireEvent.click(await screen.findByRole("button", { name: /: see its edits$/ }));
    await screen.findByRole("region", { name: /^Edits to / });
    fireEvent.click(screen.getByRole("tab", { name: /cinder session 2/ }));
    await waitFor(() => expect(useHive.getState().sheet).toBeNull());
    fireEvent.click(screen.getByRole("tab", { name: /cinder session 1/ }));
    await screen.findByText("Reply 119");
    expect(screen.queryByRole("region", { name: /^Edits to / })).toBeNull();
  });
});

describe("RV10: a level the process reports is the session's choice", () => {
  test("a typed /effort read back replaces the level chosen, for the next start", async () => {
    const session = await openCinder();
    fireEvent.change(screen.getByRole("combobox", { name: "Effort" }), { target: { value: "low" } });
    act(() => void fake.live.warm({ session, cwd: "E:\\dev\\cinder", start: { kind: "resume" }, model: null, effort: "low", mode: null, resumeUnknown: false }));
    await waitFor(() => expect(useHive.getState().live[session]?.effort).toBe("low"));
    // The user typed /effort high; the engine read it back.
    act(() => fake.live.emitState({ ...fake.live.liveState(session)!, effort: "high", revision: 1000 }));
    await waitFor(() => expect(useHive.getState().choices[session]?.effort).toBe("high"));
  });

  test("with no level chosen, the level read is not made a choice", async () => {
    const session = await openCinder();
    warm(session);
    await waitFor(() => expect(useHive.getState().live[session]?.process.kind).toBe("live"));
    // A typed /effort high, read back.
    act(() => fake.live.emitState({ ...fake.live.liveState(session)!, effort: "high", revision: 1000 }));
    await waitFor(() => expect(useHive.getState().live[session]?.effort).toBe("high"));
    // The next start leaves the level to the CLI (the user's own settings), as before.
    expect(useHive.getState().choices[session]?.effort ?? null).toBeNull();
  });
});

describe("the re-review", () => {
  test("RR2: a level just picked is not replaced by the old one still reported", async () => {
    const session = await openCinder((f) => {
      // The CLI has not answered the pick yet.
      f.setEffort = async (s, level) => {
        f.calls.push(`setEffort ${s} ${level}`);
      };
    });
    act(() => void fake.live.warm({ session, cwd: "E:\\dev\\cinder", start: { kind: "resume" }, model: null, effort: "high", mode: null, resumeUnknown: false }));
    await waitFor(() => expect(useHive.getState().live[session]?.effort).toBe("high"));
    fireEvent.change(screen.getByRole("combobox", { name: "Effort" }), { target: { value: "low" } });
    act(() => fake.live.emitState({ ...fake.live.liveState(session)!, effort: "high", revision: 2000 }));
    await waitFor(() => expect(useHive.getState().live[session]?.revision).toBe(2000));
    expect(useHive.getState().choices[session]?.effort).toBe("low");
  });
});
