// Phase 7b.45, t547 (the user's choice A of 2026-12-04): a subagent's calls on the timeline, read
// only when its Agent bar is expanded, in lanes under the session's own, on the same time axis.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { Calls } from "./chat/ToolCalls";
import { createFake } from "./fake";
import type { CallRecord } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
const T = Date.UTC(2026, 11, 4, 12, 0, 0);
const at = (s: number) => new Date(T + s * 1000).toISOString();
const call = (id: string, name: string, from: number, to: number, job: string | null = null): CallRecord => ({
  id,
  name,
  subject: null,
  item: `r-${id}`,
  started: at(from),
  ended: at(to),
  failed: false,
  error: null,
  job,
  inputBytes: 10,
  outputBytes: 10,
});

let asked: string[];

beforeEach(() => {
  useHive.setState(initial, true);
  asked = [];
  const fake = createFake({ now: T });
  setIpc({
    ...fake,
    toolCalls: async (session: string) => {
      asked.push(`toolCalls ${session}`);
      return session === "s" ? [call("t1", "Agent", 0, 30, "agent"), call("t2", "Bash", 40, 42)] : [call("c1", "Read", 2, 3), call("c2", "Grep", 5, 8)];
    },
    openAgent: async (_session: string, job: string) => {
      asked.push(`openAgent ${job}`);
      return { session: `agent:${job}`, items: [], more: false, complete: true };
    },
  });
});

afterEach(cleanup);

const bars = () => [...document.querySelectorAll(".timeline-bar")];

describe("a subagent's calls on the timeline", () => {
  test("read only on expanding its Agent bar, drawn under the session's own, and folded away again", async () => {
    render(<Calls session="s" view="timeline" />);
    await waitFor(() => expect(bars()).toHaveLength(2));
    expect(asked.filter((a) => a.startsWith("openAgent"))).toEqual([]);
    fireEvent.click(screen.getByRole("button", { name: "Show the subagent's calls" }));
    await waitFor(() => expect(bars()).toHaveLength(4));
    expect(asked).toContain("openAgent t1");
    expect(asked).toContain("toolCalls agent:t1");
    const sub = bars().filter((b) => b.classList.contains("sub"));
    expect(sub.map((b) => b.getAttribute("aria-label"))).toEqual([expect.stringMatching(/^Subagent: Read/), expect.stringMatching(/^Subagent: Grep/)]);
    // Under the session's own lanes.
    const own = bars().filter((b) => !b.classList.contains("sub"));
    const lowest = Math.max(...own.map((b) => parseFloat((b as HTMLElement).style.top)));
    for (const b of sub) expect(parseFloat((b as HTMLElement).style.top)).toBeGreaterThan(lowest);
    act(() => fireEvent.click(screen.getByRole("button", { name: "Hide the subagent's calls" })));
    expect(bars()).toHaveLength(2);
  });

  test("an Antigravity helper's call, on the session's own timeline, is tinted as a subagent's", async () => {
    setIpc({
      ...createFake({ now: T }),
      toolCalls: async () => [call("t1", "invoke_subagent", 0, 1), call("d47cc696:call_9", "run_command", 2, 4)],
    });
    render(<Calls session="s" view="timeline" />);
    await waitFor(() => expect(bars()).toHaveLength(2));
    expect(bars().filter((b) => b.classList.contains("sub"))).toHaveLength(1);
  });
});
