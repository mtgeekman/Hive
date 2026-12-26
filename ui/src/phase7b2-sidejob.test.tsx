// Phase 7b.2, a side job's row (issues_10-23-2026, "a subagent's report shows as my message";
// enhancement side-job-row): clicking the row opens the job in the sheet, and the subagent's
// report, which the CLI files as a queued message from a peer, sits in the row behind Expand. A
// report whose call is not read shows on its own, never as the user's message.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { Item, LiveJob, LiveState, ReplyBlock, Report, SessionPage, ToolCall } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile, showEveryCall } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  showEveryCall(fake);
});

afterEach(() => cleanup());

const preview = (text: string) => ({ text, fullLen: text.length, source: { offset: 500, len: 10, block: 0 } });

function tool(id: string, name: string, extra: Partial<ToolCall>): ReplyBlock {
  return {
    kind: "tool",
    id,
    name,
    subject: null,
    agent: null,
    background: false,
    job: null,
    jobState: null,
    time: "2026-10-19T10:00:00.000Z",
    input: preview("{}"),
    result: null,
    reports: [],
    ...extra,
  };
}

const result = (text: string, extra: Partial<NonNullable<ToolCall["result"]>> = {}): NonNullable<ToolCall["result"]> => ({
  text: preview(text),
  isError: false,
  images: [],
  time: "2026-10-19T10:00:04.200Z",
  detail: null,
  launched: false,
  task: null,
  ...extra,
});

const report = (text: string, time = "2026-10-19T10:01:00.000Z"): Report => ({ time, text });

/** An Agent call that started Explore to map callers, done. */
const explore = (extra: Partial<ToolCall>) =>
  tool("t1", "Agent", { subject: "map callers", agent: "Explore", job: "agent", jobState: "done", ...extra });

function reply(id: string, pos: number, blocks: ReplyBlock[]): Item {
  return { id, pos, time: null, abandoned: false, body: { kind: "reply", model: "claude-test", apiError: null, blocks } };
}

function handback(id: string, pos: number, text: string, call: string | null): Item {
  return { id, pos, time: null, abandoned: false, body: { kind: "handback", agent: "ag1", name: "Explore", report: text, call } };
}

/** Opens atlas's latest session on a page of exactly `items`. */
async function openWith(items: Item[]) {
  const page: SessionPage = { session: "atlas-s0", items, more: false, complete: true };
  const open = fake.openSession.bind(fake);
  fake.openSession = async (s) => {
    await open(s);
    return page;
  };
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  return screen.findByRole("region", { name: "Conversation" });
}

/** The session's live state with a process up since `sinceMs`. */
const running = (sinceMs: number, jobs: LiveJob[]): LiveState => ({
  session: "atlas-s0",
  revision: 1,
  textSeq: 0,
  process: { kind: "live", pid: 1, sinceMs },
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
  jobs,
  foreground: [],
  overlay: null,
  notice: null,
  refused: null,
  info: null,
  sites: [],
  proposals: [],
  elicitations: [],
});

const rowOf = (conversation: HTMLElement, subject: string) =>
  within(conversation).getByText(subject).closest(".job-row") as HTMLElement;

describe("a side job's row", () => {
  test("clicking it opens the job in the sheet: a subagent's transcript, a shell's output", async () => {
    const conversation = await openWith([
      reply("reply:j", 0, [
        explore({ result: result("found") }),
        tool("t2", "Bash", {
          subject: "cargo test --watch",
          background: true,
          job: "shell",
          jobState: "started",
          result: result("Command running in background", { launched: true, task: "b7" }),
        }),
      ]),
    ]);
    fireEvent.click(within(conversation).getByRole("button", { name: /^Started Explore as a side job/ }));
    expect(await screen.findByRole("region", { name: "subagent Explore" })).toBeDefined();
    await waitFor(() => expect(fake.calls).toContain("openAgent atlas-s0 t1"));
    fireEvent.click(within(conversation).getByRole("button", { name: /^Started a background shell as a side job/ }));
    expect(await screen.findByRole("region", { name: "background shell cargo test --watch" })).toBeDefined();
    await waitFor(() => expect(fake.calls).toContain("taskOutput atlas-s0 b7 end"));
  });

  // 7b.50: as the panel reads it (side-jobs.test.ts).
  test("a job begun before the session's process reads stopped, unless this process resumed it", async () => {
    const conversation = await openWith([
      reply("reply:j", 0, [
        tool("t2", "Bash", { subject: "npm run dev", background: true, job: "shell", jobState: "started", result: result("Command running in background", { launched: true, task: "b7" }) }),
        explore({ jobState: "started", background: true, result: result("launched", { launched: true }) }),
      ]),
    ]);
    const began = Date.parse("2026-10-19T10:00:00.000Z");
    const shown = (subject: string) => rowOf(conversation, subject).querySelector(".job-state")?.textContent;
    const put = (sinceMs: number, jobs: LiveJob[]) =>
      act(() =>
        useHive.setState((s) => ({
          live: { ...s.live, "atlas-s0": running(sinceMs, jobs) },
          facts: { ...s.facts, "atlas-s0": { ...s.facts["atlas-s0"]!, jobs: [{ id: "t1", kind: "agent", name: "Explore", detail: null, state: "started", started: null, ended: null, task: null, agent: "ag1" }] } },
        })),
      );
    put(began, []);
    expect([shown("npm run dev"), shown("map callers")]).toEqual(["started", "started"]);
    put(began + 1, []);
    expect([shown("npm run dev"), shown("map callers")]).toEqual(["stopped", "stopped"]);
    put(began + 1, [{ taskId: "ag1", toolUseId: "t9", kind: "agent", description: null, state: "started", startedMs: began + 5, endedMs: null }]);
    expect([shown("npm run dev"), shown("map callers")]).toEqual(["stopped", "started"]);
  });

  test("a subagent's report is in its row behind Expand, as Markdown, and nowhere else", async () => {
    const conversation = await openWith([
      reply("reply:j", 0, [
        explore({ result: result("This agent's report was delivered to you as a message."), reports: [report("Found **23** callers.")] }),
      ]),
      handback("line:h1", 10, "Found **23** callers.", "t1"),
    ]);
    const row = rowOf(conversation, "map callers");
    expect(within(row).getByText("Report")).toBeDefined();
    expect(within(conversation).queryByText("23")).toBeNull();
    fireEvent.click(within(row).getByRole("button", { name: "Expand" }));
    expect((await within(row).findByText("23")).tagName).toBe("STRONG");
    // The hand-back's own item shows no row: no bubble as if the user sent it, no second copy.
    expect(conversation.querySelectorAll(".prompt-bubble")).toHaveLength(0);
    expect(within(conversation).queryByText("Report from Explore")).toBeNull();
    expect(within(conversation).getAllByText("23")).toHaveLength(1);
    fireEvent.click(within(row).getByRole("button", { name: "Collapse" }));
    expect(within(conversation).queryByText("23")).toBeNull();
  });

  test("a subagent resumed hands back again: both reports, oldest first", async () => {
    const conversation = await openWith([
      reply("reply:j", 0, [explore({ result: result("x"), reports: [report("First."), report("Second.", "2026-10-19T10:09:00.000Z")] })]),
    ]);
    const row = rowOf(conversation, "map callers");
    expect(within(row).getByText("2 reports")).toBeDefined();
    fireEvent.click(within(row).getByRole("button", { name: "Expand" }));
    const shown = within(row).getAllByText(/^(First|Second)\.$/).map((p) => p.textContent);
    expect(shown).toEqual(["First.", "Second."]);
  });

  test("a subagent run in place that handed nothing back: its result is its report", async () => {
    const conversation = await openWith([reply("reply:j", 0, [explore({ result: result("Found **23** callers.") })])]);
    const row = rowOf(conversation, "map callers");
    fireEvent.click(within(row).getByRole("button", { name: "Expand" }));
    expect((await within(row).findByText("23")).tagName).toBe("STRONG");
  });

  test("a subagent launched in the background, a running one and a shell have no report yet", async () => {
    const launched = result("Async agent launched", { launched: true });
    const conversation = await openWith([
      reply("reply:j", 0, [
        tool("t1", "Agent", { subject: "in the background", agent: "Explore", job: "agent", jobState: "done", result: launched }),
        tool("t2", "Agent", { subject: "still running", agent: "Explore", job: "agent", jobState: "started" }),
        tool("t3", "Bash", { subject: "cargo bench", background: true, job: "shell", jobState: "done", result: result("ok", { launched: true }) }),
      ]),
    ]);
    for (const subject of ["in the background", "still running", "cargo bench"]) {
      expect(within(rowOf(conversation, subject)).queryByRole("button", { name: "Expand" }), subject).toBeNull();
    }
  });

  test("a side job that failed to start keeps its error behind Expand", async () => {
    const conversation = await openWith([
      reply("reply:j", 0, [
        tool("t2", "Bash", { subject: "cargo bench", background: true, job: "shell", jobState: "failed", result: result("spawn failed: no such file", { isError: true }) }),
      ]),
    ]);
    const row = rowOf(conversation, "cargo bench");
    expect(within(row).getByText("Error")).toBeDefined();
    fireEvent.click(within(row).getByRole("button", { name: "Expand" }));
    expect(within(row).getByText("spawn failed: no such file")).toBeDefined();
  });

  test("a report whose call is not read shows on its own, never as the user's message", async () => {
    const conversation = await openWith([handback("line:h3", 0, "From **elsewhere**.", null)]);
    const row = within(conversation).getByText("Report from Explore").closest(".job-report") as HTMLElement;
    expect(conversation.querySelectorAll(".prompt-bubble")).toHaveLength(0);
    fireEvent.click(within(row).getByRole("button", { name: "Expand" }));
    expect((await within(row).findByText("elsewhere")).tagName).toBe("STRONG");
  });

  test("a skill run as a subagent shows its report too", async () => {
    const conversation = await openWith([
      reply("reply:s", 0, [tool("t4", "Skill", { subject: "doc-reconcile", result: result("Launching skill"), reports: [report("Docs **match**.")] })]),
    ]);
    const row = within(conversation).getByRole("button", { name: /^Skill doc-reconcile/ }).closest(".tool") as HTMLElement;
    fireEvent.click(within(row).getByRole("button", { name: "Expand" }));
    expect((await within(row).findByText("match")).tagName).toBe("STRONG");
  });

  test("Expand stays expanded when the session is shown again", async () => {
    const conversation = await openWith([reply("reply:j", 0, [explore({ result: result("x"), reports: [report("Found **23** callers.")] })])]);
    fireEvent.click(within(rowOf(conversation, "map callers")).getByRole("button", { name: "Expand" }));
    fireEvent.keyDown(window, { key: "Escape" });
    fireEvent.click(await findTile("atlas"));
    const again = await screen.findByRole("region", { name: "Conversation" });
    expect((await within(again).findByText("23")).tagName).toBe("STRONG");
  });
});
