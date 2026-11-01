// A divider's drag, the one pointer handling of the composer's top edge and the preview's left edge
// (7b.9 item 2): the press takes the pointer, each move says the value at the pointer, and the
// release keeps it. Each grip says what its value is and what its keys do.

import { type PointerEvent, useRef, useState } from "react";

export type Grip<Start> = {
  /** What a press starts from; `null` when it starts no drag. */
  begin: (e: PointerEvent<HTMLDivElement>) => Start | null;
  /** The value with the pointer where it is now. */
  value: (start: Start, e: PointerEvent<HTMLDivElement>) => number;
  /** The value the drag started at. */
  from: (start: Start) => number;
  /** The value as dragged; `null` when the drag is over. */
  onDrag: (value: number | null) => void;
  /** A release that moved the value. */
  keep: (value: number) => void;
  /** A release that moved nothing (each half of a double click is one). */
  still?: (grip: HTMLDivElement, e: PointerEvent<HTMLDivElement>) => void;
};

export function useGrip<Start>(grip: Grip<Start>) {
  const drag = useRef<{ pointer: number; start: Start } | null>(null);
  const [dragging, setDragging] = useState(false);

  const end = () => {
    drag.current = null;
    setDragging(false);
    grip.onDrag(null);
  };

  const handlers = {
    onPointerDown: (e: PointerEvent<HTMLDivElement>) => {
      if (e.button !== 0) return;
      const start = grip.begin(e);
      if (start === null) return;
      // No text selected on the way.
      e.preventDefault();
      e.currentTarget.setPointerCapture?.(e.pointerId);
      drag.current = { pointer: e.pointerId, start };
      setDragging(true);
    },
    onPointerMove: (e: PointerEvent<HTMLDivElement>) => {
      const d = drag.current;
      if (d?.pointer !== e.pointerId) return;
      // No button down: the release never reached us (the window lost the mouse), so the drag is
      // over and keeps nothing (7b.9 review finding 8), and with no release to end the capture it
      // must be let go, or the next click anywhere lands here (re-review RR1).
      if (e.buttons === 0) {
        if (e.currentTarget.hasPointerCapture?.(e.pointerId)) e.currentTarget.releasePointerCapture(e.pointerId);
        end();
      } else grip.onDrag(grip.value(d.start, e));
    },
    onPointerUp: (e: PointerEvent<HTMLDivElement>) => {
      const d = drag.current;
      if (d?.pointer !== e.pointerId) return;
      const value = grip.value(d.start, e);
      if (value !== grip.from(d.start)) grip.keep(value);
      else grip.still?.(e.currentTarget, e);
      end();
    },
    onPointerCancel: end,
  };

  return { dragging, handlers };
}
