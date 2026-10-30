// The preview pane beside a session (Phase 7b.5, enhancement preview-pane): a browser for an http
// or https address the user gives (a dev server, docs, staging), the project's last one kept
// (decided 2026-10-27, with pillar 3's amendment of that day). Each project has its own page
// (Phase 7b.6), a WebView2 the shell lays over `.preview-surface`; this draws the bar above it and
// tells the shell where the surface is. A session's preview tools drive the same page, shown or
// hidden. The page is a native surface over Hive's, so nothing Hive draws can cover it: while the
// settings page, Ctrl K, the close dialog, an image or a link's menu covers the window, the pane is
// hidden, and shown again after. The store keeps each project's address as its page says it loads.

import { type FormEvent, useEffect, useRef, useState } from "react";
import { ipc, type PreviewRect } from "../ipc";
import { previewable, useHive } from "../store";

function rectOf(el: HTMLElement): PreviewRect {
  const r = el.getBoundingClientRect();
  return { x: r.left, y: r.top, width: r.width, height: r.height };
}

const sameRect = (a: PreviewRect, b: PreviewRect) => a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height;

/**
 * The pane's calls to the shell, one after another in the order made (review RV2): each runs as
 * a task of its own there, so a hide sent while the first show (which makes the page) is on its
 * way could land first and leave the page shown.
 */
let paneCalls: Promise<unknown> = Promise.resolve();
function inOrder<T>(call: () => Promise<T>): Promise<T> {
  const next = paneCalls.then(call, call);
  paneCalls = next.catch(() => undefined);
  return next;
}

/**
 * Where the page goes next, while a placement waits in the queue: a newer one replaces it, so a
 * resize drag sends the newest spot once the shell answers, not every frame's (re-review RR2: a
 * hide no longer waits behind a row of stale placements).
 */
let placeWaiting: { project: string; at: PreviewRect } | null = null;
function placeLatest(project: string, at: PreviewRect) {
  const queued = placeWaiting !== null;
  placeWaiting = { project, at };
  if (queued) return;
  void inOrder(() => {
    const newest = placeWaiting ?? { project, at };
    placeWaiting = null;
    return ipc().previewPlace(newest.project, newest.at);
  });
}

export function PreviewPane({ project }: { project: string }) {
  const kept = useHive((s) => s.settings?.previews?.[project] ?? null);
  // A link's menu too (7b.6 review finding 9): it opens where the pointer is, often by the pane.
  const covered = useHive(
    (s) =>
      s.settingsOpen || s.paletteOpen || s.closeAsked !== null || s.image !== null || s.linkMenu !== null || s.commandsOpen !== null,
  );
  const setPreviewOpen = useHive((s) => s.setPreviewOpen);
  const setPreviewAddress = useHive((s) => s.setPreviewAddress);
  const openLink = useHive((s) => s.openLink);
  const surface = useRef<HTMLDivElement>(null);
  const [typed, setTyped] = useState(kept ?? "");
  const [refused, setRefused] = useState<string | null>(null);
  const showing = kept !== null && !covered;

  // Another project's pane shows its own address; a page that loads somewhere new (a link
  // followed, a session's call) puts that address in the bar.
  const [shownFor, setShownFor] = useState({ project, kept });
  if (shownFor.project !== project || shownFor.kept !== kept) {
    if (shownFor.project !== project) setRefused(null);
    setShownFor({ project, kept });
    setTyped(kept ?? "");
  }

  // Shown over the surface with the kept address, or hidden.
  useEffect(() => {
    const el = surface.current;
    if (!el) return;
    if (showing && kept !== null) {
      const at = rectOf(el);
      // A new address starts a navigation: the page's word of the one before is not kept. The
      // same address shown again (after a cover, another project) only shows the page, where an
      // app's own routes may have taken it with no load (7b.6 re-review RR4).
      const go = useHive.getState().expectPreview(project, kept);
      // A show still queued when the project has come to keep another address is dropped: the
      // newer address's own show follows, and this one would take the page back to where it was,
      // whose load would ask for the newer again (7b.6 review finding 5).
      const current = () => (useHive.getState().settings?.previews?.[project] ?? null) === kept;
      void inOrder(() => (current() ? ipc().previewShow(project, kept, at, go) : Promise.resolve(true)))
        // A new address the page is at already: no load comes to end the wait, so it ends here.
        .then((coming) => go && !coming && useHive.getState().previewArrived(project, kept))
        .catch((e: unknown) => setRefused(String(e)));
    } else void inOrder(() => ipc().previewHide(project));
  }, [showing, kept, project]);
  // The page is hidden when the pane goes or another project's takes its place; a session's
  // calls still reach it.
  useEffect(() => () => void inOrder(() => ipc().previewHide(project)), [project]);

  // The page follows the surface wherever the chat's layout puts it (review RV3): a move with no
  // change of size (the rail opening shrinks the chat and the right panel, and the pane moves)
  // fires no resize, so the surface's rectangle is read each frame while it shows, and the page
  // is placed again only when the rectangle changed (review RV8: one call per change).
  useEffect(() => {
    const el = surface.current;
    if (!el || !showing) return;
    let placed = rectOf(el);
    let frame = requestAnimationFrame(function follow() {
      const at = rectOf(el);
      if (!sameRect(at, placed)) {
        placed = at;
        placeLatest(project, at);
      }
      frame = requestAnimationFrame(follow);
    });
    return () => cancelAnimationFrame(frame);
  }, [showing, project]);

  const go = (e: FormEvent) => {
    e.preventDefault();
    const address = typed.trim();
    if (!previewable(address)) {
      setRefused("Give an http or https address, such as http://localhost:5173");
      return;
    }
    setRefused(null);
    void setPreviewAddress(project, address);
  };

  // The close button closes the project's page (decided 2026-10-28); going elsewhere only hides it.
  const close = () => {
    void inOrder(() => ipc().previewClose(project));
    setPreviewOpen(false);
  };

  return (
    <section className="preview" aria-label="Preview">
      <form className="preview-bar" onSubmit={go}>
        <button type="button" className="icon-button" aria-label="Back" title="Back" disabled={!showing} onClick={() => void inOrder(() => ipc().previewGo(project, "back"))}>
          ‹
        </button>
        <button type="button" className="icon-button" aria-label="Forward" title="Forward" disabled={!showing} onClick={() => void inOrder(() => ipc().previewGo(project, "forward"))}>
          ›
        </button>
        <button type="button" className="icon-button" aria-label="Reload" title="Reload" disabled={!showing} onClick={() => void inOrder(() => ipc().previewGo(project, "reload"))}>
          ↻
        </button>
        <input
          className="preview-address"
          aria-label="Address"
          placeholder="http://localhost:5173"
          spellCheck={false}
          value={typed}
          onChange={(e) => setTyped(e.target.value)}
        />
        <button type="submit" className="button">
          Go
        </button>
        <button type="button" className="button" disabled={kept === null} onClick={() => kept && openLink(kept)}>
          Open in browser
        </button>
        <button type="button" className="icon-button" aria-label="Close the preview" title="Close the preview" onClick={close}>
          ×
        </button>
      </form>
      {refused && <p className="preview-refused" role="alert">{refused}</p>}
      <div ref={surface} className="preview-surface">
        {kept === null && <p className="preview-empty">Type an address above to preview it here. Each project remembers its own.</p>}
      </div>
    </section>
  );
}
