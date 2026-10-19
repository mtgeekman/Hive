// jsdom lays nothing out, so every element measures 0 by 0. The chat's virtualized list shows
// only the rows that fit its scroller, and measures each row by its `offsetHeight`, so both are
// given a size here: each row is `ROW` tall, and the scroller is taller than every test's rows,
// so the list never scrolls and the tests see the whole conversation. Virtualization itself is
// measured in the real app, by the bench mode.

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
] as const) {
  const original = Object.getOwnPropertyDescriptor(HTMLElement.prototype, name);
  Object.defineProperty(HTMLElement.prototype, name, {
    configurable: true,
    get(this: HTMLElement) {
      return size(this, axis) ?? original?.get?.call(this) ?? 0;
    },
  });
}
