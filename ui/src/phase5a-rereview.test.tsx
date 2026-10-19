// Regression tests for the Phase 5a re-review (the UI); each names the finding it pins.

import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { Item, ReplyBlock, SessionPage, ToolCall } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const preview = (text: string) => ({ text, fullLen: text.length, source: { offset: 500, len: 10, block: 0 } });

function job(id: string, extra: Partial<ToolCall>): ReplyBlock {
  return {
    kind: "tool",
    id,
    name: "Agent",
    subject: `job ${id}`,
    agent: "Explore",
    background: false,
    job: "agent",
    jobState: "started",
    time: "2026-10-19T10:00:00.000Z",
    input: preview("{}"),
    result: null,
    ...extra,
  };
}

async function openWith(blocks: ReplyBlock[]) {
  const items: Item[] = [{ id: "reply:x", pos: 0, time: null, abandoned: false, body: { kind: "reply", model: null, apiError: null, blocks } }];
  const page: SessionPage = { session: "atlas-s0", items, more: false, complete: true };
  const open = fake.openSession.bind(fake);
  fake.openSession = async (s) => {
    await open(s);
    return page;
  };
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /^atlas,/ }));
  return screen.findByRole("region", { name: "Conversation" });
}

const rowOf = (conversation: HTMLElement, subject: string) =>
  within(conversation).getByText(subject).closest(".job-row") as HTMLElement;

describe("Phase 5a re-review", () => {
  test("RR3: a side job's row says what core says of it, with or without a result", async () => {
    const launched = { text: preview("Async agent launched"), isError: false, images: 0, time: null, detail: null, launched: true };
    const conversation = await openWith([
      job("t1", {}),
      job("t2", { jobState: "stopped", result: launched }),
      job("t3", { jobState: "started", result: launched }),
    ]);
    expect(rowOf(conversation, "job t1").textContent).toContain("started");
    expect(rowOf(conversation, "job t1").textContent).not.toContain("no result");
    expect(rowOf(conversation, "job t2").textContent).toContain("stopped");
    expect(rowOf(conversation, "job t3").textContent).toContain("started");
    expect(rowOf(conversation, "job t3").textContent).not.toContain("done");
  });

});
