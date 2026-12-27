// The divider on the left edge of the panel at the window's right (7b.52, the user's request of
// 2026-12-27): a session's own panel, and the Messages pane that takes its place. The width is kept
// in Hive's settings in pixels, one for both and for all projects; a double click puts the default
// back, and Left and Right do the same as a drag. It lies inside the panel, since beside it may be a
// page of the preview, a native surface nothing Hive draws can lie over.

import { type CSSProperties, useState } from "react";
import { Tip } from "../chrome/Tip";
import { RIGHT_PANEL_WIDTH_DEFAULT, RIGHT_PANEL_WIDTH_MAX, RIGHT_PANEL_WIDTH_MIN } from "../generated/core";
import { useHive } from "../store";
import { CHAT_MIN, PANE_MIN } from "./PreviewGrip";
import { useGrip } from "./useGrip";

/** How far Left or Right moves the divider, in pixels. */
export const PANEL_STEP = 20;

/** The width `px` asks for, within the limits, leaving the conversation and a side pane their least. */
export function fitPanel(px: number, panel: HTMLElement): number {
  const around = panel.parentElement;
  const whole = around?.getBoundingClientRect().width ?? 0;
  const room = whole > 0 ? whole - CHAT_MIN - (around?.querySelector(".side-pane") ? PANE_MIN : 0) : RIGHT_PANEL_WIDTH_MAX;
  return Math.round(Math.max(RIGHT_PANEL_WIDTH_MIN, Math.min(RIGHT_PANEL_WIDTH_MAX, room, px)));
}

/** The panel's width as a style for it, and what its divider needs. */
export function usePanelWidth() {
  const [dragged, setDragged] = useState<number | null>(null);
  const kept = useHive((s) => s.settings?.rightPanelWidth ?? null);
  const width = dragged ?? kept ?? RIGHT_PANEL_WIDTH_DEFAULT;
  return { style: { "--panel-width": `${width}px` } as CSSProperties, grip: { width, onDrag: setDragged } };
}

export function PanelGrip({ width, onDrag }: { width: number; onDrag: (px: number | null) => void }) {
  const keep = useHive((s) => s.setRightPanelWidth);
  const { dragging, handlers } = useGrip({
    begin: (e) => {
      const panel = e.currentTarget.closest<HTMLElement>(".right-panel");
      if (!panel) return null;
      const px = panel.getBoundingClientRect().width;
      return { panel, x: e.clientX, px, from: fitPanel(px, panel) };
    },
    value: (d, e) => fitPanel(d.px + d.x - e.clientX, d.panel),
    from: (d) => d.from,
    onDrag,
    keep: (px) => void keep(px),
    still: (grip) => grip.focus({ preventScroll: true }),
  });
  return (
    <Tip text="Drag to resize the panel; double-click for its default width">
      <div
        className={`preview-grip panel-grip${dragging ? " dragging" : ""}`}
        role="separator"
        aria-orientation="vertical"
        aria-label="Right panel width"
        aria-valuemin={RIGHT_PANEL_WIDTH_MIN}
        aria-valuemax={RIGHT_PANEL_WIDTH_MAX}
        aria-valuenow={width}
        aria-valuetext={`${width} pixels`}
        tabIndex={0}
        {...handlers}
        onDoubleClick={() => void keep(null)}
        onKeyDown={(e) => {
          if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
          e.preventDefault();
          const panel = e.currentTarget.closest<HTMLElement>(".right-panel");
          if (!panel) return;
          // From the width drawn: the one kept may be more than the window has room for.
          void keep(fitPanel(panel.getBoundingClientRect().width + (e.key === "ArrowLeft" ? PANEL_STEP : -PANEL_STEP), panel));
        }}
      />
    </Tip>
  );
}
