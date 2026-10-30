// Hive's own tooltip (Phase 7b.8, item 50, decided 2026-10-29): styled, and quicker than the
// browser's `title`. It shows after `TIP_DELAY` on hover or at once on keyboard focus, and at once
// when another tip closed within `TIP_CHAIN` (moving along a row of controls). It sits below the
// control, or above when below would leave the window, and is drawn in a portal so no clipping
// parent cuts it. The control is described by it (`aria-describedby`) while it shows. The tip
// listens on a wrapper drawn as `display: contents`, so the control lays out as if unwrapped.
//
// A preview page is a native surface over Hive's window, so a tip cannot be drawn over it; a
// control beside the pane has its tip on the other side.

import { type ReactElement, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import "./tip.css";

/** How long the pointer rests on a control before its tip shows. */
export const TIP_DELAY = 300;
/** A tip closed this recently lets the next one show at once. */
export const TIP_CHAIN = 500;
/** The gap between the control and its tip, and the tip and the window's edge. */
const GAP = 6;

let lastClosed = Number.NEGATIVE_INFINITY;

type Props = {
  /** What the control is for. */
  text: string;
  /** The one control it is for, a button as a rule. */
  children: ReactElement;
};

export function Tip({ text, children }: Props) {
  const id = useId();
  const [shown, setShown] = useState(false);
  const [at, setAt] = useState<{ left: number; top: number } | null>(null);
  const [wrapper, setWrapper] = useState<HTMLSpanElement | null>(null);
  const anchor = wrapper?.firstElementChild ?? null;
  const tip = useRef<HTMLDivElement>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const cancel = () => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
  };
  const show = (now: boolean) => {
    cancel();
    if (now || performance.now() - lastClosed < TIP_CHAIN) setShown(true);
    else timer.current = setTimeout(() => setShown(true), TIP_DELAY);
  };
  const hide = () => {
    cancel();
    setShown((was) => {
      if (was) lastClosed = performance.now();
      return false;
    });
    setAt(null);
  };

  useEffect(() => cancel, []);

  // The control inside is described by the tip while it shows.
  useEffect(() => {
    if (!shown || !anchor) return;
    const before = anchor.getAttribute("aria-describedby");
    anchor.setAttribute("aria-describedby", id);
    return () => {
      if (before === null) anchor.removeAttribute("aria-describedby");
      else anchor.setAttribute("aria-describedby", before);
    };
  }, [shown, anchor, id]);

  // Esc closes a tip that shows, and leaves the key to whatever else takes it.
  useEffect(() => {
    if (!shown) return;
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      lastClosed = performance.now();
      setShown(false);
      setAt(null);
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [shown]);

  useLayoutEffect(() => {
    if (!shown || !anchor || !tip.current) return;
    const box = anchor.getBoundingClientRect();
    const own = tip.current.getBoundingClientRect();
    const below = box.bottom + GAP;
    const top = below + own.height + GAP > window.innerHeight ? box.top - GAP - own.height : below;
    const centred = box.left + box.width / 2 - own.width / 2;
    const left = Math.min(Math.max(GAP, centred), window.innerWidth - own.width - GAP);
    setAt({ left, top: Math.max(GAP, top) });
  }, [shown, text, anchor]);

  return (
    <>
      <span
        ref={setWrapper}
        className="tip-anchor"
        onPointerEnter={() => show(false)}
        onPointerLeave={hide}
        onPointerDown={hide}
        onFocus={(e) => {
          // Focus from the keyboard shows the tip at once; a click's focus does not.
          if (e.target.matches(":focus-visible")) show(true);
        }}
        onBlur={hide}
      >
        {children}
      </span>
      {shown &&
        createPortal(
          <div
            ref={tip}
            id={id}
            role="tooltip"
            className="tip"
            style={at ? { left: at.left, top: at.top } : { visibility: "hidden", left: 0, top: 0 }}
          >
            {text}
          </div>,
          document.body,
        )}
    </>
  );
}
