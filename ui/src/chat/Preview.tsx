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
    if (showing && kept !== null) void ipc().previewShow(kept, rectOf(el)).catch((e: unknown) => setRefused(String(e)));
    else void ipc().previewHide();
  }, [showing, kept]);
  useEffect(() => () => void ipc().previewHide(), []);

  // The page follows the surface as the chat's layout changes.
  useEffect(() => {
    const el = surface.current;
    if (!el || !showing) return;
    const place = () => void ipc().previewPlace(rectOf(el));
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(place);
    observer?.observe(el);
    window.addEventListener("resize", place);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", place);
    };
  }, [showing]);

  // A link followed in the page: the bar says where it is, and the project keeps it.
  const projectNow = useRef(project);
  useEffect(() => {
    projectNow.current = project;
  });
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let gone = false;
    void ipc()
      .onPreviewUrl((url) => {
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
        <button type="button" className="icon-button" aria-label="Back" title="Back" disabled={!showing} onClick={() => void ipc().previewGo("back")}>
          ‹
        </button>
        <button type="button" className="icon-button" aria-label="Forward" title="Forward" disabled={!showing} onClick={() => void ipc().previewGo("forward")}>
          ›
        </button>
        <button type="button" className="icon-button" aria-label="Reload" title="Reload" disabled={!showing} onClick={() => void ipc().previewGo("reload")}>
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
