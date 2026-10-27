// The preview pane beside a session (Phase 7b.5, enhancement preview-pane): a browser for an http
// or https address the user gives (a dev server, docs, staging), the project's last one kept
// (decided 2026-10-27, with pillar 3's amendment of that day). The page itself is a second
// WebView2 the shell lays over `.preview-surface`; this draws the bar above it and tells the shell
// where the surface is. The page is a native surface over Hive's, so nothing Hive draws can cover
// it: while the settings page, Ctrl K, the close dialog or an image covers the window, the pane is
// hidden, and shown again after.

import { type FormEvent, useEffect, useRef, useState } from "react";
import { ipc, type PreviewRect } from "../ipc";
import { useHive } from "../store";

/** Whether an address can be kept: http or https with something after the scheme, no spaces. */
export function previewable(address: string): boolean {
  return /^https?:\/\/\S+$/i.test(address.trim());
}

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

export function PreviewPane({ project }: { project: string }) {
  const kept = useHive((s) => s.settings?.previews?.[project] ?? null);
  const covered = useHive((s) => s.settingsOpen || s.paletteOpen || s.closeAsked !== null || s.image !== null);
  const setPreviewOpen = useHive((s) => s.setPreviewOpen);
  const setPreviewAddress = useHive((s) => s.setPreviewAddress);
  const openLink = useHive((s) => s.openLink);
  const surface = useRef<HTMLDivElement>(null);
  const [typed, setTyped] = useState(kept ?? "");
  const [refused, setRefused] = useState<string | null>(null);
  const showing = kept !== null && !covered;

  // Another project's pane shows its own address.
  const [shownFor, setShownFor] = useState(project);
  if (shownFor !== project) {
    setShownFor(project);
    setTyped(kept ?? "");
    setRefused(null);
  }

  // Shown over the surface with the kept address, or hidden; hidden when the pane goes.
  useEffect(() => {
    const el = surface.current;
    if (!el) return;
    if (showing && kept !== null) {
      const at = rectOf(el);
      void inOrder(() => ipc().previewShow(kept, at)).catch((e: unknown) => setRefused(String(e)));
    } else void inOrder(() => ipc().previewHide());
  }, [showing, kept]);
  useEffect(() => () => void inOrder(() => ipc().previewHide()), []);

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
        void inOrder(() => ipc().previewPlace(at));
      }
      frame = requestAnimationFrame(follow);
    });
    return () => cancelAnimationFrame(frame);
  }, [showing]);

  // A link followed in the page: the bar says where it is, and the project keeps it, while that
  // project's page shows (review RV4: a late event after a switch is not the new project's).
  const projectNow = useRef(project);
  const showingNow = useRef(showing);
  useEffect(() => {
    projectNow.current = project;
    showingNow.current = showing;
  });
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let gone = false;
    void ipc()
      .onPreviewUrl((url) => {
        if (!showingNow.current) return;
        setTyped(url);
        const s = useHive.getState();
        if (previewable(url) && s.settings?.previews?.[projectNow.current] !== url) void s.setPreviewAddress(projectNow.current, url);
      })
      .then((stop) => {
        if (gone) stop();
        else unlisten = stop;
      });
    return () => {
      gone = true;
      unlisten?.();
    };
  }, []);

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

  return (
    <section className="preview" aria-label="Preview">
      <form className="preview-bar" onSubmit={go}>
        <button type="button" className="icon-button" aria-label="Back" title="Back" disabled={!showing} onClick={() => void inOrder(() => ipc().previewGo("back"))}>
          ‹
        </button>
        <button type="button" className="icon-button" aria-label="Forward" title="Forward" disabled={!showing} onClick={() => void inOrder(() => ipc().previewGo("forward"))}>
          ›
        </button>
        <button type="button" className="icon-button" aria-label="Reload" title="Reload" disabled={!showing} onClick={() => void inOrder(() => ipc().previewGo("reload"))}>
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
        <button type="button" className="icon-button" aria-label="Close the preview" title="Close the preview" onClick={() => setPreviewOpen(false)}>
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
