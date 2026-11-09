// Hive's own tooltip (Phase 7b.8, item 50, decided 2026-10-29): styled, and quicker than the
// browser's `title`. It shows after `TIP_DELAY` on hover or at once on keyboard focus, and at once
// when another tip closed within `TIP_CHAIN` (moving along a row of controls). It sits below the
// control, or above when below would leave the window, and is drawn in a portal so no clipping
// parent cuts it. The control is described by it (`aria-describedby`) while it shows. The tip
// listens on a wrapper drawn as `display: contents`, so the control lays out as if unwrapped.
//
// A preview page is a native surface over Hive's window, so a tip cannot be drawn over it: while
// the page shows, a tip that would land on it goes to the control's other side, or beside the page
// (`placed`). A tip with no text does not show, for a control that only sometimes has one.

import { type ReactElement, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { previewCovered, previewIsOpen, useHive } from "../store";
import "./tip.css";

/** How long the pointer rests on a control before its tip shows. */
export const TIP_DELAY = 300;
/** A tip closed this recently lets the next one show at once. */
export const TIP_CHAIN = 500;
/** The gap between the control and its tip, and the tip and the window's edge. */
const GAP = 6;

let lastClosed = Number.NEGATIVE_INFINITY;

type Box = { left: number; top: number; right: number; bottom: number };

const overlaps = (a: Box, b: Box) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;

/**
 * Where a tip `size` goes for a control at `box`, in a window `room`: below the control, or above
 * when below would leave the window, centred and kept inside it. With a preview `page` showing,
 * one that would land on the page goes to the control's other side, and failing that beside the
 * page, on the control's side of it.
 */
export function placed(
  box: Box,
  size: { width: number; height: number },
  room: { width: number; height: number },
  page: Box | null,
): { left: number; top: number } {
  const below = box.bottom + GAP;
  const above = box.top - GAP - size.height;
  const centred = box.left + (box.right - box.left) / 2 - size.width / 2;
  let left = Math.min(Math.max(GAP, centred), room.width - size.width - GAP);
  let top = below + size.height + GAP > room.height ? above : below;
  const on = (l: number, t: number): Box => ({ left: l, top: t, right: l + size.width, bottom: t + size.height });
  if (page && overlaps(on(left, top), page)) {
    const other = top === below ? above : below;
    const fits = other >= GAP && other + size.height + GAP <= room.height;
    if (fits && !overlaps(on(left, other), page)) top = other;
    else if ((box.left + box.right) / 2 <= page.left) left = Math.max(GAP, page.left - GAP - size.width);
    else left = Math.min(room.width - size.width - GAP, page.right + GAP);
  }
  return { left, top: Math.max(GAP, top) };
}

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
  // With no text there is no tip, and a control's text may go while the pointer rests on it.
  const showing = shown && text !== "";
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
    if (!showing || !anchor) return;
    const before = anchor.getAttribute("aria-describedby");
    anchor.setAttribute("aria-describedby", id);
    return () => {
      if (before === null) anchor.removeAttribute("aria-describedby");
      else anchor.setAttribute("aria-describedby", before);
    };
  }, [showing, anchor, id]);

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
    if (!showing || !anchor || !tip.current) return;
    const state = useHive.getState();
    const page = previewIsOpen(state) && !previewCovered(state) ? document.querySelector(".preview-surface") : null;
    setAt(
      placed(
        anchor.getBoundingClientRect(),
        tip.current.getBoundingClientRect(),
        { width: window.innerWidth, height: window.innerHeight },
        page?.getBoundingClientRect() ?? null,
      ),
    );
  }, [showing, text, anchor]);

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
      {showing &&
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
