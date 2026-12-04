// WebView2's own right-click menu (7b.45, the user's request of 2026-12-04): Back, Refresh, Save
// as and Print mean nothing over Hive's page, so it is suppressed everywhere but where it helps:
// a text box or an editable region (Cut, Copy, Paste, spelling; the terminal's hidden text box,
// which xterm moves under the pointer, so its Paste stays), and selected text (Copy). Hive's own
// menus prevent the browser's themselves. The preview pane is a page of its own and keeps its menu.

import { useEffect } from "react";

/** The inputs text is typed into; a checkbox, a radio or a range has nothing to cut or paste. */
const TEXT_INPUTS = new Set(["text", "search", "url", "email", "password", "number", "tel"]);

/** Whether a right-click on `target`, with `selected` the page's selected text, keeps the browser's menu. */
export function browserMenuWanted(target: EventTarget | null, selected: string): boolean {
  if (selected.trim() !== "") return true;
  if (!(target instanceof Element)) return false;
  if (target instanceof HTMLTextAreaElement) return !target.disabled;
  if (target instanceof HTMLInputElement) return !target.disabled && TEXT_INPUTS.has(target.type);
  return target.closest("[contenteditable='true'], [contenteditable='']") !== null;
}

/** Suppresses the browser's menu over the page while mounted, as [`browserMenuWanted`] says. */
export function useNoBrowserMenu() {
  useEffect(() => {
    const onMenu = (e: MouseEvent) => {
      if (!browserMenuWanted(e.target, window.getSelection()?.toString() ?? "")) e.preventDefault();
    };
    document.addEventListener("contextmenu", onMenu);
    return () => document.removeEventListener("contextmenu", onMenu);
  }, []);
}
