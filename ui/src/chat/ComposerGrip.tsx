// The composer's top edge as a grip (Phase 7b.6, item 36, decided 2026-10-28): dragging it up
// makes the message box taller, down shorter, and the height is kept in Hive's settings; a double
// click puts the default back. Up and Down do the same from the keyboard. It replaces the
// textarea's own grip, which sat at the bottom by Send and grew the box upward as it was pulled
// down.

import type { RefObject } from "react";
import { Tip } from "../chrome/Tip";
import { COMPOSER_MAX, COMPOSER_MIN } from "../generated/core";
import { useHive } from "../store";
import { useGrip } from "./useGrip";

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
  const drawn = () => input.current?.getBoundingClientRect().height ?? COMPOSER_MIN;
  const { dragging, handlers } = useGrip({
    begin: (e) => ({ y: e.clientY, height: drawn() }),
    value: (d, e) => fit(d.height + d.y - e.clientY),
    from: (d) => fit(d.height),
    onDrag,
    keep: (px) => void setComposerHeight(px),
    // A press takes no focus (no text is selected on the way), so a click gives it. The band overlaps
    // the box's top, where a click means to type (item 127).
    still: (grip, e) => {
      const box = input.current;
      if (box && e.clientY >= box.getBoundingClientRect().top) box.focus({ preventScroll: true });
      else grip.focus({ preventScroll: true });
    },
  });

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
        {...handlers}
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
