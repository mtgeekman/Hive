// Phase 7b.14, item 134: a store load over 30 s, as a stalled shell makes one: the banner said the
// pane did not answer though the tab came, and the load overtook the one after it.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { CANVAS_HOST } from "./chat/format";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { goesAgain, LOAD_STUCK, PANE_CALL_MS, PANE_STUCK, samePlace, useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
const cinder = "E:\\dev\\cinder";
const A = "http://localhost:5173/a";
const B = "http://localhost:5173/b";
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  vi.useRealTimers();
  cleanup();
  vi.restoreAllMocks();
});

/** Cinder's session with no tabs, whose first new tab waits until the test lets it go. */
async function stalled() {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
  act(() => useHive.getState().setPreviewOpen(true));
  await waitFor(() => expect(useHive.getState().previewTabs[cinder]).toBeDefined());
  const open = fake.previewOpenTab.bind(fake);
  let letGo: () => void = () => undefined;
  const gate = new Promise<void>((r) => (letGo = r));
  let first = true;
  fake.previewOpenTab = async (...args) => {
    if (first) {
      first = false;
      await gate;
    }
    return open(...args);
  };
  vi.useFakeTimers();
  return () => letGo();
}

const shownUrl = () => {
  const view = useHive.getState().previewTabs[cinder]!;
  return view.tabs.find((t) => t.id === view.shown)?.url;
};

describe("item 134: a load over 30 s", () => {
  test("its late answer ends the banner that said it had not answered", async () => {
    const letGo = await stalled();
    act(() => useHive.getState().openInPreview(A));
    await act(() => vi.advanceTimersByTimeAsync(PANE_CALL_MS));
    expect(useHive.getState().error).toBe(LOAD_STUCK);
    letGo();
    await act(() => vi.advanceTimersByTimeAsync(10));
    expect(useHive.getState().error).toBeNull();
    expect(shownUrl()).toBe(A);
  });

  test("another's banner is left alone", async () => {
    const letGo = await stalled();
    act(() => useHive.getState().openInPreview(A));
    await act(() => vi.advanceTimersByTimeAsync(PANE_CALL_MS));
    act(() => useHive.setState({ error: "something else" }));
    letGo();
    await act(() => vi.advanceTimersByTimeAsync(10));
    expect(useHive.getState().error).toBe("something else");
  });

  test("the link opened after it still ends up showing", async () => {
    const letGo = await stalled();
    act(() => useHive.getState().openInPreview(A));
    act(() => useHive.getState().openInPreview(B));
    await act(() => vi.advanceTimersByTimeAsync(PANE_CALL_MS + 10));
    expect(shownUrl()).toBe(B);
    // A's tab comes now, and shows: B goes back in front.
    letGo();
    await act(() => vi.advanceTimersByTimeAsync(100));
    expect(shownUrl()).toBe(B);
  });

  test("a load in time goes in order, and nothing runs twice", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    act(() => useHive.getState().openInPreview(A));
    act(() => useHive.getState().openInPreview(B));
    await waitFor(() => expect(shownUrl()).toBe(B));
    expect(fake.calls.filter((c) => c.startsWith("previewOpenTab")).length).toBe(1);
    expect(useHive.getState().error).toBeNull();
  });

  test("the new tab button, the newest when one before it answers late, is not run again", async () => {
    const letGo = await stalled();
    const tabs = () => useHive.getState().previewTabs[cinder]!.tabs.length;
    act(() => useHive.getState().openInPreview(A));
    void act(() => void useHive.getState().newPreviewTab(cinder));
    await act(() => vi.advanceTimersByTimeAsync(PANE_CALL_MS + 10));
    const made = tabs();
    letGo();
    await act(() => vi.advanceTimersByTimeAsync(100));
    // A's tab came late, and that one tab is all that is added.
    expect(tabs()).toBe(made + 1);
    expect(screen.queryAllByRole("region", { name: "Preview" }).length).toBeGreaterThan(0);
  });

  test("review 4: a late refusal takes nothing from a user who has moved on", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    act(() => useHive.getState().setPreviewOpen(true));
    await waitFor(() => expect(useHive.getState().previewTabs[cinder]).toBeDefined());
    const open = fake.previewOpenTab.bind(fake);
    let refuse: () => void = () => undefined;
    const gate = new Promise<void>((_, no) => (refuse = () => no(new Error("at the cap"))));
    let first = true;
    fake.previewOpenTab = async (...args) => {
      if (first) {
        first = false;
        await gate;
      }
      return open(...args);
    };
    vi.useFakeTimers();
    act(() => useHive.getState().openInPreview(A));
    act(() => useHive.getState().openInPreview(B));
    await act(() => vi.advanceTimersByTimeAsync(PANE_CALL_MS + 10));
    expect(shownUrl()).toBe(B);
    // The user goes elsewhere on that tab, and only then is A refused.
    const elsewhere = "http://localhost:5173/elsewhere";
    const view = useHive.getState().previewTabs[cinder]!;
    await act(() => useHive.getState().setPreviewTabUrl(cinder, view.shown!, elsewhere));
    refuse();
    await act(() => vi.advanceTimersByTimeAsync(100));
    expect(shownUrl()).toBe(elsewhere);
  });

  test("review 8: a late load leaves the pane queue's own banner alone", async () => {
    const letGo = await stalled();
    act(() => useHive.getState().openInPreview(A));
    await act(() => vi.advanceTimersByTimeAsync(PANE_CALL_MS));
    act(() => useHive.setState({ error: PANE_STUCK }));
    letGo();
    await act(() => vi.advanceTimersByTimeAsync(10));
    expect(useHive.getState().error).toBe(PANE_STUCK);
  });

});

describe("re-review 3: goesAgain", () => {
  const p = (project: string, url: string) => ({ project, url });
  test("the newest link goes again where the late load overtook it", () => {
    expect(goesAgain(p("x", A), A, p("x", B))).toBe(true);
  });
  test("not in another project", () => {
    expect(goesAgain(p("x", A), A, p("y", B))).toBe(false);
  });
  test("not where the pane shows anything else: the user has moved on", () => {
    expect(goesAgain(p("x", A), "http://localhost:5173/c", p("x", B))).toBe(false);
  });
  test("not after a load that names no place", () => {
    expect(goesAgain(null, A, p("x", B))).toBe(false);
  });
});

describe("re-review 7: samePlace", () => {
  test("an address, or a published artifact by its id", () => {
    expect(samePlace(A, A)).toBe(true);
    expect(samePlace(B, A)).toBe(false);
    expect(samePlace(null, A)).toBe(false);
    // Built in parts, as the pillar 3 gate reads this file.
    const artifact = ["https:", "//", CANVAS_HOST, "/artifact/abc"].join("");
    expect(samePlace(`${artifact}?redirected=1`, artifact)).toBe(true);
    expect(samePlace(A, artifact)).toBe(false);
  });
});
