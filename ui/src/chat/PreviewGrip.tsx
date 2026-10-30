// The divider between the conversation and the preview pane (Phase 7b.9, item 61, decided
// 2026-10-30): dragging it resizes the pane, the width kept in Hive's settings as a share of the
// chat's width, one for all projects; a double click puts the default back, and Left and Right do
// the same as a drag from the keyboard.

import { useRef, useState } from "react";
import { Tip } from "../chrome/Tip";
import { PREVIEW_WIDTH_DEFAULT, PREVIEW_WIDTH_MAX, PREVIEW_WIDTH_MIN } from "../generated/core";
import { useHive } from "../store";

/** The pane's least width while the window has room, as in `.preview`. */
const PANE_MIN = 320;
/** The conversation's least width beside the pane, as in `.chat-view:has(.preview) .chat-main`. */
const CHAT_MIN = 360;
/** How far Left or Right moves the divider, in thousandths of the chat's width. */
export const GRIP_STEP = 20;

/** The share a pane `px` wide takes beside what is around it: whole thousandths, within limits. */
export function fit(px: number, pane: HTMLElement): number {
  const chat = pane.previousElementSibling?.getBoundingClientRect();
  const whole = pane.parentElement?.getBoundingClientRect().width ?? 0;
  if (!chat || whole <= 0) return PREVIEW_WIDTH_DEFAULT;
  const most = pane.getBoundingClientRect().right - chat.left - CHAT_MIN;
  // The conversation's minimum wins when the window has no room for both.
  const width = Math.min(most, Math.max(PANE_MIN, px));
  return Math.min(PREVIEW_WIDTH_MAX, Math.max(PREVIEW_WIDTH_MIN, Math.round((width / whole) * 1000)));
}

export function PreviewGrip({ width, onDrag }: { width: number; onDrag: (share: number | null) => void }) {
  const setPreviewWidth = useHive((s) => s.setPreviewWidth);
  const drag = useRef<{ pointer: number; pane: HTMLElement; x: number; px: number; from: number } | null>(null);
  const [dragging, setDragging] = useState(false);

  const end = () => {
    drag.current = null;
    setDragging(false);
    onDrag(null);
  };

  return (
    <Tip text="Drag to resize the preview; double-click for its default width">
      <div
        className={`preview-grip${dragging ? " dragging" : ""}`}
        role="separator"
        aria-orientation="vertical"
        aria-label="Preview width"
        aria-valuemin={PREVIEW_WIDTH_MIN}
        aria-valuemax={PREVIEW_WIDTH_MAX}
        aria-valuenow={width}
        aria-valuetext={`${Math.round(width / 10)} percent`}
        tabIndex={0}
        onPointerDown={(e) => {
          const pane = e.currentTarget.closest<HTMLElement>(".preview");
          if (e.button !== 0 || !pane) return;
          // No text selected on the way.
          e.preventDefault();
          e.currentTarget.setPointerCapture?.(e.pointerId);
          // By how far the pointer moves: it is pressed anywhere on the divider, not on the edge.
          const px = pane.getBoundingClientRect().width;
          drag.current = { pointer: e.pointerId, pane, x: e.clientX, px, from: fit(px, pane) };
          setDragging(true);
        }}
        onPointerMove={(e) => {
          const d = drag.current;
          if (d?.pointer !== e.pointerId) return;
          // No button down: the release never reached us (the window lost the mouse), so the drag
          // is over and keeps nothing (review finding 8), and with no release to end the capture it
          // must be let go, or the next click anywhere lands here (re-review RR1).
          if (e.buttons === 0) {
            if (e.currentTarget.hasPointerCapture?.(e.pointerId)) e.currentTarget.releasePointerCapture(e.pointerId);
            end();
          } else onDrag(fit(d.px + d.x - e.clientX, d.pane));
        }}
        onPointerUp={(e) => {
          const d = drag.current;
          if (d?.pointer !== e.pointerId) return;
          const share = fit(d.px + d.x - e.clientX, d.pane);
          // A click that moved nothing keeps nothing (each half of a double click is one). It takes
          // the focus for Left and Right, which the press's preventDefault held back; a drag leaves
          // the focus where it was.
          if (share !== d.from) void setPreviewWidth(share);
          else e.currentTarget.focus({ preventScroll: true });
          end();
        }}
        onPointerCancel={end}
        onDoubleClick={() => void setPreviewWidth(null)}
        onKeyDown={(e) => {
          if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
          e.preventDefault();
          const pane = e.currentTarget.closest<HTMLElement>(".preview");
          if (!pane) return;
          // From the width drawn: the share kept may be more than the window has room for.
          const whole = pane.parentElement?.getBoundingClientRect().width ?? 0;
          const step = ((e.key === "ArrowLeft" ? GRIP_STEP : -GRIP_STEP) / 1000) * whole;
          void setPreviewWidth(fit(pane.getBoundingClientRect().width + step, pane));
        }}
      />
    </Tip>
  );
}
