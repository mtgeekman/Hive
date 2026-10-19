// Regression tests for the Phase 4 re-review (round two, the UI); each names the finding it pins.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake, type FakeOptions } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { loaded } from "./test-items";

const initial = useHive.getState();
let fake: Fake;

function start(options: FakeOptions = {}) {
  fake = createFake({ now: Date.now(), ...options });
  setIpc(fake);
  render(<App />);
}

/** A promise and the function that settles it. */
function gate(): { wait: Promise<void>; open: () => void } {
  let open!: () => void;
  const wait = new Promise<void>((resolve) => (open = resolve));
  return { wait, open };
}

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

const tile = (name: string) => screen.findByRole("button", { name: new RegExp(`^${name},`) });
const calls = (prefix: string) => fake.calls.filter((c) => c.startsWith(prefix));
const session = () => useHive.getState().sessions["atlas-s0"]!;

describe("Phase 4 re-review", () => {
  test("R2-1: a dropped tile stays on top until its place is saved", async () => {
    start();
    const atlas = await tile("atlas");
    const saved = gate();
    const place = fake.place.bind(fake);
    fake.place = async (key, cell) => {
      await saved.wait;
      return place(key, cell);
    };
    fireEvent.pointerDown(atlas, { button: 0, pointerId: 1, clientX: 0, clientY: 0 });
    fireEvent.pointerMove(atlas, { pointerId: 1, clientX: 165, clientY: 4 });
    fireEvent.pointerUp(atlas, { pointerId: 1, clientX: 165, clientY: 4 });
    expect(atlas.classList.contains("dragging")).toBe(true);
    await act(async () => {
      saved.open();
      await saved.wait;
    });
    await waitFor(() => expect(atlas.classList.contains("dragging")).toBe(false));
  });

  test("R2-2a: an earlier page that came back empty during the history read is asked for again", async () => {
    start({ pendingHistory: true });
    fireEvent.click(await tile("atlas"));
    await screen.findByText("Reply 119");
    const answered = gate();
    const earlier = fake.earlier.bind(fake);
    let first = true;
    fake.earlier = async (s, before) => {
      if (!first) return earlier(s, before);
      first = false;
      const page = await earlier(s, before); // computed while the history is still being read
      await answered.wait;
      return page;
    };
    fireEvent.click(screen.getByRole("button", { name: "Show earlier messages" }));
    // R3-1: the queued fetch starts a microtask later; let it ask while the history is pending.
    await waitFor(() => expect(calls("earlier")).toHaveLength(1));
    act(() => fake.finishHistory("atlas-s0"));
    await act(async () => {
      answered.open();
      await answered.wait;
    });
    await waitFor(() => expect(loaded("atlas-s0")).toContain("Prompt 20 in atlas-s0"));
    expect(calls("earlier")).toHaveLength(2);
  });

  test("R3-2: two tiles dropped before either save answers both stay on top", async () => {
    start();
    const atlas = await tile("atlas");
    const beacon = await tile("beacon");
    const saved = gate();
    const place = fake.place.bind(fake);
    fake.place = async (key, cell) => {
      await saved.wait;
      return place(key, cell);
    };
    const drop = (el: HTMLElement, x: number, y: number) => {
      fireEvent.pointerDown(el, { button: 0, pointerId: 1, clientX: x, clientY: y });
      fireEvent.pointerMove(el, { pointerId: 1, clientX: x + 165, clientY: y + 4 });
      fireEvent.pointerUp(el, { pointerId: 1, clientX: x + 165, clientY: y + 4 });
    };
    drop(atlas, 0, 0); // cell (0, 0) at the field's origin
    drop(beacon, -80, -138.564); // cell (0, -1)
    expect(atlas.classList.contains("dragging")).toBe(true);
    expect(beacon.classList.contains("dragging")).toBe(true);
    await act(async () => {
      saved.open();
      await saved.wait;
    });
    await waitFor(() => expect(atlas.classList.contains("dragging")).toBe(false));
    expect(beacon.classList.contains("dragging")).toBe(false);
  });

  test("R2-2b: an earlier page asked for while the window is refetched is not lost", async () => {
    start({ pendingHistory: true });
    fireEvent.click(await tile("atlas"));
    await screen.findByText("Reply 119");
    const refetched = gate();
    const latest = fake.latest.bind(fake);
    fake.latest = async (s, count) => {
      await refetched.wait;
      return latest(s, count);
    };
    act(() => fake.finishHistory("atlas-s0"));
    await waitFor(() => expect(screen.getByRole("button", { name: "Show earlier messages" })).toBeDefined());
    fireEvent.click(screen.getByRole("button", { name: "Show earlier messages" }));
    await act(async () => {
      refetched.open();
      await refetched.wait;
    });
    await waitFor(() => expect(calls("earlier")).toHaveLength(1));
    await waitFor(() => expect(loaded("atlas-s0")).toContain("Prompt 20 in atlas-s0"));
    expect(loaded("atlas-s0").filter((line) => line === "Reply 119")).toHaveLength(1);
  });

  test("R2-2c: a first page that answers after the history read does not replace the window", async () => {
    start({ pendingHistory: true });
    const opened = gate();
    const open = fake.openSession.bind(fake);
    fake.openSession = async (s) => {
      const page = await open(s); // the first page, taken before the history read moved r119
      await opened.wait;
      return page;
    };
    fireEvent.click(await tile("atlas"));
    await waitFor(() => expect(calls("openSession")).toHaveLength(1));
    act(() => fake.finishHistory("atlas-s0", "reply:atlas-s0-r119"));
    await act(async () => {
      opened.open();
      await opened.wait;
    });
    await waitFor(() => expect(calls("latest")).toHaveLength(1));
    await waitFor(() => expect(session().loading).toBe(false));
    expect(session().complete).toBe(true);
    expect(session().items.map((i) => i.id)).not.toContain("reply:atlas-s0-r119");
  });

  test("R2-3: a history read that succeeds clears an earlier page's error", async () => {
    start({ pendingHistory: true });
    fireEvent.click(await tile("atlas"));
    await screen.findByText("Reply 119");
    const earlier = fake.earlier.bind(fake);
    fake.earlier = async () => {
      throw "cannot read that page";
    };
    fireEvent.click(screen.getByRole("button", { name: "Show earlier messages" }));
    expect(await screen.findByText("cannot read that page")).toBeDefined();
    fake.earlier = earlier;
    act(() => fake.finishHistory("atlas-s0"));
    await waitFor(() => expect(screen.queryByText("cannot read that page")).toBeNull());
  });
});
