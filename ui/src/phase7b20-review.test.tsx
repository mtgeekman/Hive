// Phase 7b.20's review, the work it wasted: each test names the finding it pins.

import { act, cleanup, render } from "@testing-library/react";
import { Profiler } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

const words = vi.hoisted(() => ({ calls: 0 }));
vi.mock("./chat/diffRows", async (original) => {
  const real = await original<typeof import("./chat/diffRows")>();
  return {
    ...real,
    changedWords: (before: string, after: string) => {
      words.calls += 1;
      return real.changedWords(before, after);
    },
  };
});

import { ProposalDiff } from "./chat/ProposalDiff";
import { Tabs } from "./chat/Tabs";
import { createFake } from "./fake";
import type { SessionFacts, SessionSummary } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();

beforeEach(async () => {
  useHive.setState(initial, true);
  const fake = createFake({ now: Date.now() });
  setIpc(fake);
  const settings = await fake.settings();
  act(() => useHive.setState({ settings: { ...settings, compactAt: 400_000 } }));
  words.calls = 0;
});

afterEach(() => cleanup());

describe("finding 7: the raw diff's changed words", () => {
  test("are worked out once for each changed row, not for each side at each render", () => {
    const before = "one a\ntwo b\nthree c\n";
    const after = "one A\ntwo b\nthree C\n";
    const view = render(<ProposalDiff before={before} after={after} markdown={false} />);
    expect(document.querySelectorAll('[data-kind="changed"]').length).toBe(2);
    view.rerender(<ProposalDiff before={before} after={after} markdown={false} />);
    view.rerender(<ProposalDiff before={before} after={after} markdown={false} />);
    expect(words.calls).toBe(2);
  });
});

describe("finding 10: the tab bar", () => {
  const summary = (id: string) =>
    ({ id, project: "E:\\p", title: id, firstPrompt: id, modifiedMs: Date.now(), messages: 2, live: false }) as unknown as SessionSummary;
  const facts = (context: number) => ({ context }) as SessionFacts;

  test("draws again when a tab's mark changes, not when any session's facts do", () => {
    act(() => useHive.setState({ facts: { a: facts(10), b: facts(10) } }));
    let renders = 0;
    render(
      <Profiler id="tabs" onRender={() => (renders += 1)}>
        <Tabs project="E:\p" sessions={[summary("a"), summary("b")]} current="a" root={null} />
      </Profiler>,
    );
    const drawn = renders;
    // Another project's session, and a tab's facts that leave its mark as it was.
    act(() => useHive.setState({ facts: { ...useHive.getState().facts, elsewhere: facts(900_000) } }));
    act(() => useHive.setState({ facts: { ...useHive.getState().facts, a: facts(20) } }));
    expect(renders).toBe(drawn);
    act(() => useHive.setState({ facts: { ...useHive.getState().facts, b: facts(450_000) } }));
    expect(renders).toBeGreaterThan(drawn);
    expect(document.querySelector('[data-session="b"] .tab-compact')).not.toBeNull();
  });
});
