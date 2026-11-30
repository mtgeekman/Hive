// Phase 7b.14, the user's check of item 124: a card's "waiting Ns" stayed at 0s, since its clock ticked
// once a minute while its label counts seconds.

import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { CardRow, ProposalRow, SiteRow } from "./chat/LiveRows";
import type { PermissionCard, ProposalCard, SiteCard } from "./generated/core";

const START = Date.UTC(2026, 10, 1, 10, 0, 0);

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(START);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const permission = (questions: PermissionCard["questions"]): PermissionCard => ({
  requestId: "r1",
  toolUseId: "t1",
  tool: "Bash",
  title: null,
  description: null,
  input: '{"command":"ls"}',
  rule: null,
  blockedPath: null,
  sinceMs: START,
  agentId: null,
  questions,
});

async function counts() {
  expect(screen.getByText("waiting 0s")).toBeDefined();
  await act(() => vi.advanceTimersByTimeAsync(5_000));
  expect(screen.getByText("waiting 5s")).toBeDefined();
  await act(() => vi.advanceTimersByTimeAsync(55_000));
  expect(screen.getByText("waiting 1m")).toBeDefined();
}

describe("a card's wait counts as it goes", () => {
  test("a permission card", async () => {
    render(<CardRow session="s" card={permission([])} />);
    await counts();
  });

  test("a question card", async () => {
    const question = { id: null, question: "Which?", header: "Pick", multiSelect: false, options: [{ label: "A", description: "", preview: null }] };
    render(<CardRow session="s" card={permission([question])} />);
    await counts();
  });

  test("a site card", async () => {
    const card: SiteCard = { requestId: "r1", host: "example.localhost", url: "http://example.localhost/", sinceMs: START, onPage: false };
    render(<SiteRow session="s" card={card} />);
    await counts();
  });

  test("a proposal card", async () => {
    const card = {
      requestId: "r1",
      sinceMs: START,
      change: { kind: "link", before: null, after: null },
    } as unknown as ProposalCard;
    render(<ProposalRow session="s" card={card} />);
    await counts();
  });
});
