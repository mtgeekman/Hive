import { configure } from "@testing-library/react";

// `findBy…` and `waitFor` give up after 5 s, not Testing Library's 1 s (7b.33, the user's choice
// of 2026-11-16): on a loaded CI runner a wait that takes milliseconds here ran past 1 s, and a
// different test failed so each time (pipelines 764, 814 and 850). No test waits for something
// that must not come, so a longer limit changes no outcome; a wait that holds is as fast as before.
configure({ asyncUtilTimeout: 5_000 });

// jsdom lays nothing out, so every element measures 0 by 0. The chat's virtualized list shows
// only the rows that fit its scroller, and measures each row by its `offsetHeight` and the
// scroller by its `clientWidth` and `clientHeight` (since virtual-core 3.19; `offset…` before), so
// both are given a size here, under either name: each row is `ROW` tall, and the scroller is
// taller than every test's rows, so the list never scrolls and the tests see the whole
// conversation. Virtualization itself is measured in the real app, by the bench mode.

const VIEWPORT = { width: 1000, height: 100_000 };
const ROW = 20;

function size(el: HTMLElement, axis: "width" | "height"): number | null {
  if (el.classList.contains("chat-scroll")) return VIEWPORT[axis];
  if (el.classList.contains("chat-line")) return axis === "height" ? ROW : VIEWPORT.width;
  return null;
}

for (const [name, axis] of [
  ["offsetWidth", "width"],
  ["offsetHeight", "height"],
  ["clientWidth", "width"],
  ["clientHeight", "height"],
] as const) {
  // `client…` lives on Element, `offset…` on HTMLElement; either way the getter is found here.
  const original =
    Object.getOwnPropertyDescriptor(HTMLElement.prototype, name) ?? Object.getOwnPropertyDescriptor(Element.prototype, name);
  Object.defineProperty(HTMLElement.prototype, name, {
    configurable: true,
    get(this: HTMLElement) {
      return size(this, axis) ?? original?.get?.call(this) ?? 0;
    },
  });
}
