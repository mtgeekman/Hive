// The composer's top edge as a grip (Phase 7b.6, item 36, decided 2026-10-28): dragging it up
// makes the message box taller, down shorter, and the height is kept in Hive's settings; a double
// click puts the default back. Up and Down do the same from the keyboard. It replaces the
// textarea's own grip, which sat at the bottom by Send and grew the box upward as it was pulled
// down.

import { type RefObject, useRef, useState } from "react";
import { Tip } from "../chrome/Tip";
import { COMPOSER_MAX, COMPOSER_MIN } from "../generated/core";
import { useHive } from "../store";

/** How far Up or Down moves the edge, in pixels. */
export const GRIP_STEP = 20;

/** The share of the window's height the message box may take at most. */
const WINDOW_SHARE = 0.6;

/** A height the message box may take: within core's range and the window's share, whole pixels. */
export function fit(px: number): number {
  const most = Math.max(COMPOSER_MIN, Math.min(COMPOSER_MAX, Math.floor(window.innerHeight * WINDOW_SHARE)));
  return Math.round(Math.min(most, Math.max(COMPOSER_MIN, px)));
}

export function ComposerGrip({ input, onDrag }: { input: RefObject<HTMLTextAreaElement | null>; onDrag: (px: number | null) => void }) {
  const kept = useHive((s) => s.settings?.composerHeight ?? null);
  const setComposerHeight = useHive((s) => s.setComposerHeight);
  const drag = useRef<{ pointer: number; y: number; from: number } | null>(null);
  const [dragging, setDragging] = useState(false);
  const drawn = () => input.current?.getBoundingClientRect().height ?? COMPOSER_MIN;

  const end = () => {
    drag.current = null;
    setDragging(false);
    onDrag(null);
  };

  return (
    <Tip text="Drag to resize the message box; double-click for its default height">
      <div
        className={`composer-grip${dragging ? " dragging" : ""}`}
        role="separator"
        aria-orientation="horizontal"
        aria-label="Message box height"
        aria-valuemin={COMPOSER_MIN}
        aria-valuemax={COMPOSER_MAX}
        aria-valuenow={kept ?? undefined}
        aria-valuetext={kept === null ? "Default height" : `${kept} pixels`}
        tabIndex={0}
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          // No text selected on the way.
          e.preventDefault();
          e.currentTarget.setPointerCapture?.(e.pointerId);
          drag.current = { pointer: e.pointerId, y: e.clientY, from: drawn() };
          setDragging(true);
        }}
        onPointerMove={(e) => {
          const d = drag.current;
          if (d?.pointer !== e.pointerId) return;
          // No button down: the release never reached us (the window lost the mouse), so the drag
          // is over and keeps nothing (7b.9 review finding 8), and with no release to end the capture
          // it must be let go, or the next click anywhere lands here (re-review RR1).
          if (e.buttons === 0) {
            if (e.currentTarget.hasPointerCapture?.(e.pointerId)) e.currentTarget.releasePointerCapture(e.pointerId);
            end();
          } else onDrag(fit(d.from + d.y - e.clientY));
        }}
        onPointerUp={(e) => {
          const d = drag.current;
          if (d?.pointer !== e.pointerId) return;
          const px = fit(d.from + d.y - e.clientY);
          // A click that moved nothing keeps nothing (each half of a double click is one).
          if (px !== fit(d.from)) void setComposerHeight(px);
          end();
        }}
        onPointerCancel={end}
        onDoubleClick={() => void setComposerHeight(null)}
        onKeyDown={(e) => {
          if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
          e.preventDefault();
          void setComposerHeight(fit(drawn() + (e.key === "ArrowUp" ? GRIP_STEP : -GRIP_STEP)));
        }}
      />
    </Tip>
  );
}
