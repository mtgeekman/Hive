// Hive's own right-click menus on the conversation's rows and the git pane's files (7b.45, t550,
// the user's choices of 2026-12-04): a message (Copy; a reply also Copy as Markdown), a tool row
// (Open, Copy input) and a git file (Stage or Unstage, Show diff). One menu for the window, held
// in the store with the picks its row gave, drawn here as the link menu is: Esc, a pick or a press
// elsewhere closes it. With text selected the browser's own menu shows instead, whose Copy takes
// the selection.

import type { MouseEvent } from "react";
import { useHive } from "../store";

/** One pick of a row's menu. */
export type RowMenuItem = { label: string; act: () => void };

/** How far from the window's right and bottom edges the menu keeps, in pixels. */
const ROOM = { width: 220, height: 120 };

/**
 * Opens a row's menu with `items` at the pointer, named `label`, unless text is selected (the
 * browser's menu then copies it). Taken from any menu of a row it sits in.
 */
export function openRowMenu(e: MouseEvent, label: string, items: RowMenuItem[]): void {
  // A menu inside the row (a link's) has taken it (7b.45 review finding 1).
  if (e.defaultPrevented) return;
  if ((window.getSelection()?.toString() ?? "").trim() !== "") return;
  e.preventDefault();
  e.stopPropagation();
  useHive.getState().openRowMenu({ x: e.clientX, y: e.clientY, label, items });
}

/** Copies `text`, saying so when the clipboard refuses. */
export function copyText(text: string): void {
  navigator.clipboard?.writeText(text).catch(() => useHive.setState({ error: "Hive could not copy to the clipboard." }));
}

export function RowMenu() {
  const menu = useHive((s) => s.rowMenu);
  const close = useHive((s) => s.closeRowMenu);
  if (!menu) return null;
  const left = Math.max(0, Math.min(menu.x, window.innerWidth - ROOM.width));
  const top = Math.max(0, Math.min(menu.y, window.innerHeight - ROOM.height));
  return (
    <>
      <div className="link-menu-catch" onPointerDown={close} onContextMenu={(e) => e.preventDefault()} />
      <div
        className="menu link-menu"
        role="menu"
        aria-label={menu.label}
        style={{ left, top }}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            // Before the window's Esc, which would close the sheet or stop a turn.
            e.preventDefault();
            close();
          }
        }}
      >
        {menu.items.map((item, i) => (
          <button
            key={item.label}
            type="button"
            role="menuitem"
            autoFocus={i === 0}
            onClick={() => {
              close();
              item.act();
            }}
          >
            {item.label}
          </button>
        ))}
      </div>
    </>
  );
}
