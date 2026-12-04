// A link's right-click menu (Phase 7b.6, item 38, decided 2026-10-28): open it in the preview pane
// beside the session in view, in the browser, or copy it. Every link Markdown draws opens it (the
// replies, tool rows, the sheet, a project's notes), so there is one for the window, drawn here.
// Esc, a choice or a press elsewhere closes it.

import { featureOn, useHive } from "../store";

/** How far from the window's right and bottom edges the menu keeps, in pixels. */
const ROOM = { width: 230, height: 140 };

export function LinkMenu() {
  const menu = useHive((s) => s.linkMenu);
  const canPreview = useHive((s) => (s.linkMenu ? s.canPreview(s.linkMenu.url) : false));
  const previewOn = useHive((s) => featureOn(s, "preview"));
  if (!menu) return null;
  const { closeLinkMenu, openInPreview, openLink } = useHive.getState();
  const choose = (act: () => void) => {
    closeLinkMenu();
    act();
  };
  const left = Math.max(0, Math.min(menu.x, window.innerWidth - ROOM.width));
  const top = Math.max(0, Math.min(menu.y, window.innerHeight - ROOM.height));
  return (
    <>
      <div className="link-menu-catch" onPointerDown={closeLinkMenu} onContextMenu={(e) => e.preventDefault()} />
      <div
        className="menu link-menu"
        role="menu"
        aria-label="Link"
        style={{ left, top }}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            // Before the window's Esc, which would close the sheet or leave the session.
            e.preventDefault();
            closeLinkMenu();
          }
        }}
      >
        <button
          type="button"
          role="menuitem"
          autoFocus
          disabled={!canPreview}
          title={canPreview ? menu.url : previewOn ? "The preview opens beside a session, for an http or https address" : "The preview is switched off in Settings"}
          onClick={() => choose(() => openInPreview(menu.url))}
        >
          Open in the preview
        </button>
        <button type="button" role="menuitem" autoFocus={!canPreview} title={menu.url} onClick={() => choose(() => openLink(menu.url))}>
          Open in browser
        </button>
        <button type="button" role="menuitem" onClick={() => choose(() => void navigator.clipboard?.writeText(menu.url))}>
          Copy link
        </button>
      </div>
    </>
  );
}
