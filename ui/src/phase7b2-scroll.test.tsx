// Phase 7b.2, "scroll does not always follow" (issues_10-23-2026). A reader at the end of the
// conversation stays there as it grows; one who scrolled up is left where they are. Whether the
// reader is at the end was judged from where they had been one scroll event before, so one step
// up stayed pinned and one step back down did not. And when the view itself changed size (the
// terminal dock opening, the working line or a notice above the composer, the composer or the
// window resized), nothing followed until the next row landed.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
const realScrollTo = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "scrollTo");
const realResizeObserver = globalThis.ResizeObserver;
let fake: Fake;

/** The view's height, which each test sets; jsdom lays nothing out. */
let view = 300;

/** Every ResizeObserver made, with what it watches, so a test can report a new size. */
const observers: Recorded[] = [];
class Recorded {
  readonly targets = new Set<Element>();
  constructor(readonly callback: ResizeObserverCallback) {
    observers.push(this);
  }
  observe(target: Element) {
    this.targets.add(target);
  }
  unobserve(target: Element) {
    this.targets.delete(target);
  }
  disconnect() {
    this.targets.clear();
  }
}

/** Tells every observer watching `el` that it changed size. */
function resize(el: HTMLElement) {
  const entry = { target: el, contentRect: { width: 1000, height: view } } as unknown as ResizeObserverEntry;
  for (const observer of observers.filter((o) => o.targets.has(el))) {
    act(() => observer.callback([entry], observer as unknown as ResizeObserver));
  }
}

/** Gives the scroller a view `view` tall over its head and rows, as laid out in the app. */
function layout(el: HTMLElement) {
  const content = () => [...el.children].reduce((sum, c) => sum + parseFloat((c as HTMLElement).style.height || "0"), 0);
  for (const name of ["offsetHeight", "clientHeight"]) Object.defineProperty(el, name, { configurable: true, get: () => view });
  for (const name of ["offsetWidth", "clientWidth"]) Object.defineProperty(el, name, { configurable: true, get: () => 1000 });
  Object.defineProperty(el, "scrollHeight", { configurable: true, get: () => Math.max(content(), view) });
}

/** The reader scrolls to `top` in one step, which fires one scroll event. */
function reach(el: HTMLElement, top: number) {
  el.scrollTop = top;
  fireEvent.scroll(el);
}

const end = (el: HTMLElement) => el.scrollHeight - el.clientHeight;
const gap = (el: HTMLElement) => end(el) - el.scrollTop;

beforeEach(() => {
  useHive.setState(initial, true);
  view = 300;
  // A scroll that moves fires a scroll event, as in a browser.
  HTMLElement.prototype.scrollTo = function (this: HTMLElement, options?: ScrollToOptions | number) {
    const top = typeof options === "object" ? options.top : undefined;
    if (top === undefined) return;
    const next = Math.max(0, Math.min(top, this.scrollHeight - this.clientHeight));
    if (next === this.scrollTop) return;
    this.scrollTop = next;
    this.dispatchEvent(new Event("scroll"));
  } as typeof HTMLElement.prototype.scrollTo;
});

afterEach(() => {
  cleanup();
  globalThis.ResizeObserver = realResizeObserver;
  if (realScrollTo) Object.defineProperty(HTMLElement.prototype, "scrollTo", realScrollTo);
  else delete (HTMLElement.prototype as Partial<HTMLElement>).scrollTo;
});

/** Opens cinder's newest session and lays its conversation out `view` tall. */
async function openCinder() {
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
  const el = screen.getByRole("region", { name: "Conversation" });
  layout(el);
  return el;
}

/** Leaves the session's tab, which keeps the reader's place. */
function leave() {
  fireEvent.click(screen.getByRole("tab", { name: /cinder session 2/ }));
  return useHive.getState().places["cinder-s0"];
}

describe("the end is judged from where the reader is now", () => {
  test("one step up from the end leaves the reader where they are as text arrives", async () => {
    const el = await openCinder();
    reach(el, end(el));
    // Up, but not so near the top that earlier messages are read.
    reach(el, 500);
    act(() => fake.live.stream("cinder-s0", "m-scroll", "More text"));
    await screen.findByText("More text");
    await new Promise((r) => setTimeout(r, 50));
    expect(el.scrollTop).toBe(500);
  });

  test("one step back down to the end follows again", async () => {
    const el = await openCinder();
    reach(el, end(el));
    reach(el, 500);
    reach(el, end(el));
    expect(leave()?.pinned).toBe(true);
  });

  test("a scroll up in several steps leaves the end, as before", async () => {
    const el = await openCinder();
    reach(el, end(el));
    reach(el, 600);
    reach(el, 500);
    expect(leave()?.pinned).toBe(false);
  });
});

describe("the conversation's view changes size", () => {
  beforeEach(() => {
    observers.length = 0;
    globalThis.ResizeObserver = Recorded as unknown as typeof ResizeObserver;
  });

  test("a reader at the end stays at the end when the view gets shorter", async () => {
    const el = await openCinder();
    // Opened at the end of a tall view; the view then shrinks (the dock opened, say).
    resize(el);
    await waitFor(() => expect(gap(el)).toBe(0));
    view = 120;
    resize(el);
    await waitFor(() => expect(gap(el)).toBe(0));
  });

  test("a reader who scrolled up stays where they were", async () => {
    const el = await openCinder();
    reach(el, 500);
    view = 200;
    resize(el);
    await new Promise((r) => setTimeout(r, 50));
    expect(el.scrollTop).toBe(500);
  });
});
