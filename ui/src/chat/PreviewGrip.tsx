// The divider between the conversation and the pane beside it, the preview's (Phase 7b.9, item 61,
// decided 2026-10-30) or the CLAUDE.md editor's (item 174): dragging it resizes the pane, the width
// kept in Hive's settings as a share of the chat's width, one for all projects; a double click puts
// the default back, and Left and Right do the same as a drag from the keyboard.

import type { CSSProperties } from "react";

import { Tip } from "../chrome/Tip";
import { PREVIEW_WIDTH_DEFAULT, PREVIEW_WIDTH_MAX, PREVIEW_WIDTH_MIN } from "../generated/core";
import { useHive } from "../store";
import { useGrip } from "./useGrip";

/** The pane's least width while the window has room. The stylesheet has it as `--preview-min`. */
export const PANE_MIN = 320;
/** The conversation's least width beside the pane. The stylesheet has it as `--chat-min`. */
export const CHAT_MIN = 360;

/** The two limits as `.chat-view` hands them to the stylesheet (7b.13, item 117): this is their one copy. */
export const PANE_LIMITS = { "--preview-min": `${PANE_MIN}px`, "--chat-min": `${CHAT_MIN}px` } as CSSProperties;
/** How far Left or Right moves the divider, in thousandths of the chat's width. */
export const GRIP_STEP = 20;

/** The share a pane `px` wide takes beside what is around it: whole thousandths, within limits. */
export function fit(px: number, pane: HTMLElement, least = PANE_MIN): number {
  const chat = pane.previousElementSibling?.getBoundingClientRect();
  const whole = pane.parentElement?.getBoundingClientRect().width ?? 0;
  if (!chat || whole <= 0) return PREVIEW_WIDTH_DEFAULT;
  const most = pane.getBoundingClientRect().right - chat.left - CHAT_MIN;
  // The conversation's minimum wins when the window has no room for both.
  const width = Math.min(most, Math.max(least, px));
  return Math.min(PREVIEW_WIDTH_MAX, Math.max(PREVIEW_WIDTH_MIN, Math.round((width / whole) * 1000)));
}

export function PreviewGrip({ width, onDrag }: { width: number; onDrag: (share: number | null) => void }) {
  const setPreviewWidth = useHive((s) => s.setPreviewWidth);
  return (
    <PaneGrip
      pane=".preview"
      label="Preview width"
      tip="Drag to resize the preview; double-click for its default width"
      least={PANE_MIN}
      width={width}
      onDrag={onDrag}
      keep={setPreviewWidth}
    />
  );
}

/**
 * The Active agents pane's divider (item 238): the preview's width, since the two take turns in one
 * place, but its own pane to measure. With the preview's grip it found no `.preview` around it, so
 * a drag and the arrow keys did nothing (the user's report, 2026-11-08).
 */
export function AgentsGrip({ width, onDrag }: { width: number; onDrag: (share: number | null) => void }) {
  const setPreviewWidth = useHive((s) => s.setPreviewWidth);
  return (
    <PaneGrip
      pane=".active-agents"
      label="Active agents width"
      tip="Drag to resize the agents pane; double-click for its default width"
      least={PANE_MIN}
      width={width}
      onDrag={onDrag}
      keep={setPreviewWidth}
    />
  );
}

/** The git pane's divider (item 265): the room's width, which it shares with the preview. */
export function GitGrip({ width, onDrag }: { width: number; onDrag: (share: number | null) => void }) {
  const setPreviewWidth = useHive((s) => s.setPreviewWidth);
  return (
    <PaneGrip
      pane=".git-room"
      label="Git pane width"
      tip="Drag to resize the git pane; double-click for its default width"
      least={PANE_MIN}
      width={width}
      onDrag={onDrag}
      keep={setPreviewWidth}
    />
  );
}

/** The Tasks pane's divider (7b.33, the user's request of 2026-11-16): the room's width, as git's. */
export function TasksGrip({ width, onDrag }: { width: number; onDrag: (share: number | null) => void }) {
  const setPreviewWidth = useHive((s) => s.setPreviewWidth);
  return (
    <PaneGrip
      pane=".tasks-pane"
      label="Tasks pane width"
      tip="Drag to resize the Tasks pane; double-click for its default width"
      least={PANE_MIN}
      width={width}
      onDrag={onDrag}
      keep={setPreviewWidth}
    />
  );
}

/** The Agent Instructions pane's least width: its toolbar's room. The stylesheet has it too. */
const INSTRUCTIONS_MIN = 380;

/**
 * The Agent Instructions pane's divider (item 174): the room's width since 7b.36 (the user's choice,
 * 2026-11-25), shared with the other side panes, never under its toolbar's room.
 */
export function InstructionsGrip({ width, onDrag }: { width: number; onDrag: (share: number | null) => void }) {
  const setPreviewWidth = useHive((s) => s.setPreviewWidth);
  return (
    <PaneGrip
      pane=".claude-md-pane"
      label="Agent Instructions width"
      tip="Drag to resize the Agent Instructions pane; double-click for its default width"
      least={INSTRUCTIONS_MIN}
      width={width}
      onDrag={onDrag}
      keep={setPreviewWidth}
    />
  );
}

function PaneGrip({
  pane: selector,
  label,
  tip,
  least,
  width,
  onDrag,
  keep,
}: {
  pane: string;
  label: string;
  tip: string;
  least: number;
  width: number;
  onDrag: (share: number | null) => void;
  keep: (share: number | null) => Promise<void>;
}) {
  const { dragging, handlers } = useGrip({
    begin: (e) => {
      const pane = e.currentTarget.closest<HTMLElement>(selector);
      if (!pane) return null;
      // By how far the pointer moves: it is pressed anywhere on the divider, not on the edge.
      const px = pane.getBoundingClientRect().width;
      return { pane, x: e.clientX, px, from: fit(px, pane, least) };
    },
    value: (d, e) => fit(d.px + d.x - e.clientX, d.pane, least),
    from: (d) => d.from,
    onDrag,
    keep: (share) => void keep(share),
    // A click takes the focus for Left and Right, which the press's preventDefault held back; a drag
    // leaves the focus where it was.
    still: (grip) => grip.focus({ preventScroll: true }),
  });

  return (
    <Tip text={tip}>
      <div
        className={`preview-grip${dragging ? " dragging" : ""}`}
        role="separator"
        aria-orientation="vertical"
        aria-label={label}
        aria-valuemin={PREVIEW_WIDTH_MIN}
        aria-valuemax={PREVIEW_WIDTH_MAX}
        aria-valuenow={width}
        aria-valuetext={`${Math.round(width / 10)} percent`}
        tabIndex={0}
        {...handlers}
        onDoubleClick={() => void keep(null)}
        onKeyDown={(e) => {
          if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
          e.preventDefault();
          const pane = e.currentTarget.closest<HTMLElement>(selector);
          if (!pane) return;
          // From the width drawn: the share kept may be more than the window has room for.
          const whole = pane.parentElement?.getBoundingClientRect().width ?? 0;
          const step = ((e.key === "ArrowLeft" ? GRIP_STEP : -GRIP_STEP) / 1000) * whole;
          void keep(fit(pane.getBoundingClientRect().width + step, pane, least));
        }}
      />
    </Tip>
  );
}
