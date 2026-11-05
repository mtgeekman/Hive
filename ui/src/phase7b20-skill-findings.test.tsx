// Phase 7b.20 item 196: a review run as a forked skill reports in its fork, out of the
// conversation, so its findings show under the Skill call's row.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { ToolRow } from "./chat/ToolRow";
import { createFake, type Fake } from "./fake";
import type { ToolCall, ToolDetail } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

const preview = (text: string) => ({ text, fullLen: text.length, source: { offset: 0, len: 10, block: 0 } });
const skillCall = (id: string, done = true): ToolCall => ({
  id,
  name: "Skill",
  subject: "code-review",
  agent: null,
  background: false,
  job: null,
  jobState: null,
  time: "2026-11-04T10:00:00.000Z",
  input: preview('{"skill":"code-review"}'),
  result: done ? { text: preview('Skill "code-review" completed (forked execution).'), isError: false, images: [], time: "2026-11-04T10:01:44.000Z", detail: null, launched: false, task: null } : null,
  reports: [],
});
const report: ToolDetail = {
  kind: "findings",
  level: null,
  findings: [
    { file: "tests/test_phase27_ctrl_c.py", line: 54, shortSummary: null, summary: "The test never goes through the CLI's real entry path.", failureScenario: "Move the ignore.", category: null, verdict: null, outcome: null },
    { file: "src/pdf_generator/ui/app.py", line: 121, shortSummary: null, summary: "A hung window can no longer be broken out of.", failureScenario: null, category: null, verdict: null, outcome: null },
  ],
  leftOut: 0,
};

function answer(detail: ToolDetail | null | Error) {
  fake.skillFindings = async (session, job) => {
    fake.calls.push(`skillFindings ${session} ${job}`);
    if (detail instanceof Error) throw detail.message;
    return detail;
  };
}

describe("item 196: a forked review's findings", () => {
  test("show under the Skill row, numbered, each opening onto the rest", async () => {
    answer(report);
    render(<ToolRow session="s" call={skillCall("k1")} root="E:\\ActionPrint" />);
    const head = await screen.findByRole("button", { name: /Review\s+2 findings/ });
    expect(head.getAttribute("aria-expanded")).toBe("true");
    const list = document.querySelector(".skill-findings ol.findings") as HTMLElement;
    expect(within(list).getAllByRole("listitem").length).toBe(2);
    expect(list.textContent).toContain("tests/test_phase27_ctrl_c.py:54");
    expect(list.textContent).toContain("The test never goes through the CLI's real entry path.");
    // The row keeps its Open, to the skill's page.
    expect(screen.getByRole("button", { name: "See what code-review did" })).toBeDefined();
    fireEvent.click(head);
    expect(document.querySelector(".skill-findings ol.findings")).toBeNull();
  });

  test("are asked once a run, however often the row is drawn", async () => {
    answer(report);
    const view = render(<ToolRow session="s" call={skillCall("k1")} root={null} />);
    await screen.findByRole("button", { name: /Review/ });
    view.unmount();
    render(<ToolRow session="s" call={skillCall("k1")} root={null} />);
    await screen.findByRole("button", { name: /Review/ });
    expect(fake.calls.filter((c) => c === "skillFindings s k1")).toHaveLength(1);
  });

  test("a skill with none, or still running, shows nothing more", async () => {
    answer(null);
    render(<ToolRow session="s" call={skillCall("k1")} root={null} />);
    await waitFor(() => expect(fake.calls).toContain("skillFindings s k1"));
    expect(screen.queryByRole("button", { name: /Review/ })).toBeNull();
    cleanup();
    render(<ToolRow session="s" call={skillCall("k2", false)} root={null} />);
    await act(async () => Promise.resolve());
    expect(fake.calls).not.toContain("skillFindings s k2");
  });

  test("a fork that could not be read says why", async () => {
    answer(new Error("The CLI wrote no transcript for this skill's fork."));
    render(<ToolRow session="s" call={skillCall("k1")} root={null} />);
    expect(await screen.findByText(/could not read what the skill's fork reported: The CLI wrote no transcript/)).toBeDefined();
  });

  // 7b.20 review finding 1: a subagent's or fork's rows are drawn under `agent:<id>`, which core
  // cannot look a skill's fork up in; asking would put an error under each Skill row there.
  test("a Skill row in a subagent's transcript asks nothing", async () => {
    answer(report);
    render(<ToolRow session="agent:a09e" call={skillCall("k1")} root={null} />);
    await act(async () => Promise.resolve());
    expect(fake.calls.some((c) => c.startsWith("skillFindings"))).toBe(false);
  });

  test("another tool's row asks nothing", async () => {
    render(<ToolRow session="s" call={{ ...skillCall("b1"), name: "Bash", subject: "ls" }} root={null} />);
    await act(async () => Promise.resolve());
    expect(fake.calls.some((c) => c.startsWith("skillFindings"))).toBe(false);
  });
});
