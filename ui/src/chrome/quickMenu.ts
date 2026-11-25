// A quick menu dropped from a header button: the Commands arrow, the Git arrow and the narrow
// header's More (7b.36, 7b.34 review finding 10 and its re-review's RR2). Each carried its own copy
// of what follows, and the Commands and More menus lacked RR2's rule that the focus going elsewhere
// closes the menu, so a dialog opened over one lost its first Esc to the menu.

import { type RefObject, useEffect, useLayoutEffect, useRef } from "react";
import { useHive } from "../store";

/**
 * While `open`, the store knows a quick menu is open (the preview page gives way to it, and other
 * Esc guards yield to it); a press outside `box` closes it; the focus going outside `box` closes it,
 * so whatever took the focus gets the next Esc; and Esc closes it before anything under it, the
 * button taking the focus back. `esc` sees Esc first and answers whether it used it (the Commands
 * menu closes an open section before the menu).
 */
export function useQuickMenu(open: boolean, box: RefObject<HTMLElement | null>, close: (refocus: boolean) => void, esc?: () => boolean): void {
  const setQuickMenu = useHive((s) => s.setQuickMenu);
  useEffect(() => {
    setQuickMenu(open);
    return () => setQuickMenu(false);
  }, [open, setQuickMenu]);
  const latest = useRef({ close, esc });
  useLayoutEffect(() => {
    latest.current = { close, esc };
  });
  useEffect(() => {
    if (!open) return;
    const away = (e: Event) => {
      if (!box.current?.contains(e.target as Node)) latest.current.close(false);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      // Taken: App's Esc, which would stop a turn or leave the session, passes a prevented key by.
      e.preventDefault();
      e.stopPropagation();
      if (latest.current.esc?.()) return;
      latest.current.close(true);
    };
    // A pointer's press, or a mouse's where no pointer event comes (a test's synthetic press).
    document.addEventListener("pointerdown", away);
    document.addEventListener("mousedown", away);
    document.addEventListener("focusin", away);
    window.addEventListener("keydown", key, true);
    return () => {
      document.removeEventListener("pointerdown", away);
      document.removeEventListener("mousedown", away);
      document.removeEventListener("focusin", away);
      window.removeEventListener("keydown", key, true);
    };
  }, [open, box]);
}
