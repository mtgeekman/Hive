// The preview pane beside a session (Phase 7b.5, enhancement preview-pane): a browser for an http
// or https address the user gives (a dev server, docs, staging), the project's last one kept
// (decided 2026-10-27, with pillar 3's amendment of that day). Each tab has its own page (Phase
// 7b.6 gave each project one), a WebView2 the shell lays over `.preview-surface`; this draws the
// bar above it and tells the shell where the surface is. A session's preview tools drive the same
// pages, shown or hidden. The page is a native surface over Hive's, so nothing Hive draws can cover it: while the
// settings page, Ctrl K, the close dialog, an image or a link's menu covers the window, the pane is
// hidden, and shown again after. The store keeps each tab's address as its page says it loads.
//
// Since Phase 7b.8 (item 52) a project's preview holds tabs, each a page of its own: a strip above
// the bar shows them, each with its close button (a middle click closes one too), and a "+" opens
// an empty tab with the address field focused, disabled at the project's cap. Core keeps the tabs
// (`preview_tabs`); closing the last one closes the pane.

import { type CSSProperties, type FormEvent, useEffect, useRef, useState } from "react";
import { Tip } from "../chrome/Tip";
import { PREVIEW_WIDTH_DEFAULT, type TabView } from "../generated/core";
import { errorText, ipc, type PageMarkdown, type PreviewRect } from "../ipc";
import { overOrStuck, previewAddress, previewCovered, shownTab, useHive } from "../store";
import { Markdown } from "./Markdown";
import { PreviewGrip } from "./PreviewGrip";

function rectOf(el: HTMLElement): PreviewRect {
  const r = el.getBoundingClientRect();
  return { x: r.left, y: r.top, width: r.width, height: r.height };
}

const sameRect = (a: PreviewRect, b: PreviewRect) => a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height;

/**
 * The pane's calls to the shell, one after another in the order made (review RV2): each runs as
 * a task of its own there, so a hide sent while the first show (which makes the page) is on its
 * way could land first and leave the page shown. One the shell never answers holds the rest only
 * for a while (item 94); its caller still hears if an answer comes.
 */
let paneCalls: Promise<unknown> = Promise.resolve();
export function inOrder<T>(call: () => Promise<T>): Promise<T> {
  const next = paneCalls.then(call);
  paneCalls = paneCalls.then(() => overOrStuck(next));
  return next;
}

/**
 * Where the page goes next, while a placement waits in the queue: a newer one replaces it, so a
 * resize drag sends the newest spot once the shell answers, not every frame's (re-review RR2: a
 * hide no longer waits behind a row of stale placements).
 */
let placeWaiting: { project: string; tab: number; at: PreviewRect } | null = null;
function placeLatest(project: string, tab: number, at: PreviewRect) {
  const queued = placeWaiting !== null;
  placeWaiting = { project, tab, at };
  if (queued) return;
  void inOrder(() => {
    const newest = placeWaiting ?? { project, tab, at };
    placeWaiting = null;
    return ipc().previewPlace(newest.project, newest.tab, newest.at);
  });
}

/**
 * What a tab is called in the strip: its page's title, else its address's host and path, or "New
 * tab" for none yet.
 */
export function tabLabel(tab: TabView, title?: string): string {
  if (title?.trim()) return title.trim();
  if (tab.url === "") return "New tab";
  try {
    const at = new URL(tab.url);
    return `${at.host}${at.pathname === "/" ? "" : at.pathname}`;
  } catch {
    return tab.url;
  }
}

export function PreviewPane({ project }: { project: string }) {
  const view = useHive((s) => s.previewTabs[project]);
  const titles = useHive((s) => s.previewTitles[project]);
  // The page size a session asked for this tab (7b.37), which the bar says and can reset.
  const viewports = useHive((s) => s.previewViewports[project]);
  // Plain values, not the object shownTab builds: a new object each read would draw forever.
  const tab = useHive((s) => shownTab(s, project)?.tab ?? null);
  const kept = useHive((s) => shownTab(s, project)?.url ?? null);
  const covered = useHive(previewCovered);
  const setPreviewOpen = useHive((s) => s.setPreviewOpen);
  const loadPreviewTabs = useHive((s) => s.loadPreviewTabs);
  const newPreviewTab = useHive((s) => s.newPreviewTab);
  const closePreviewTab = useHive((s) => s.closePreviewTab);
  const switchPreviewTab = useHive((s) => s.switchPreviewTab);
  const setPreviewTabUrl = useHive((s) => s.setPreviewTabUrl);
  const openLink = useHive((s) => s.openLink);
  // The pane's width: as its divider is being dragged, else as kept (item 61), else its default.
  const [dragged, setDragged] = useState<number | null>(null);
  const keptWidth = useHive((s) => s.settings?.previewWidth ?? null);
  const width = dragged ?? keptWidth ?? PREVIEW_WIDTH_DEFAULT;
  const surface = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const [typed, setTyped] = useState(kept ?? "");
  const [refused, setRefused] = useState<string | null>(null);
  // A reset of the page size that failed (7b.37 re-review RR1), until one works (third round T2).
  const [sizeProblem, setSizeProblem] = useState<string | null>(null);
  // The page as a session's markdown read sees it, in place of the page (7b.47, t679).
  const [asMarkdown, setAsMarkdown] = useState(false);
  const showing = kept !== null && tab !== null && !covered && !asMarkdown;

  // The project's tabs are read once the pane shows it.
  useEffect(() => {
    if (view === undefined) void loadPreviewTabs(project);
  }, [view, project, loadPreviewTabs]);

  // Another project's or tab's pane shows its own address; a page that loads somewhere new (a
  // link followed, a session's call) puts that address in the bar.
  const [shownFor, setShownFor] = useState({ project, tab, kept });
  if (shownFor.project !== project || shownFor.tab !== tab || shownFor.kept !== kept) {
    if (shownFor.project !== project) {
      setRefused(null);
      setSizeProblem(null);
    }
    setShownFor({ project, tab, kept });
    setTyped(kept ?? "");
  }

  // Shown over the surface with the kept address, or hidden.
  useEffect(() => {
    const el = surface.current;
    if (!el) return;
    if (showing && kept !== null && tab !== null) {
      const at = rectOf(el);
      // A new address starts a navigation: the page's word of the one before is not kept. The
      // same address shown again (after a cover, another project) only shows the page, where an
      // app's own routes may have taken it with no load (7b.6 re-review RR4).
      const go = useHive.getState().expectPreview(project, tab, kept);
      // A show still queued when the project has come to keep another address is dropped: the
      // newer address's own show follows, and this one would take the page back to where it was,
      // whose load would ask for the newer again (7b.6 review finding 5).
      const current = () => {
        const now = shownTab(useHive.getState(), project);
        return now?.tab === tab && now.url === kept;
      };
      void inOrder(() => (current() ? ipc().previewShow(project, tab, kept, at, go) : Promise.resolve(true)))
        // A new address the page is at already: no load comes to end the wait, so it ends here.
        .then((coming) => go && !coming && useHive.getState().previewArrived(project, tab, kept))
        .catch((e: unknown) => setRefused(String(e)));
    } else void inOrder(() => ipc().previewHide(project));
  }, [showing, kept, project, tab]);
  // The page is hidden when the pane goes or another project's takes its place; a session's
  // calls still reach it.
  useEffect(() => () => void inOrder(() => ipc().previewHide(project)), [project]);

  // The page follows the surface wherever the chat's layout puts it (review RV3): a move with no
  // change of size (the rail opening shrinks the chat and the right panel, and the pane moves)
  // fires no resize, so the surface's rectangle is read each frame while it shows, and the page
  // is placed again only when the rectangle changed (review RV8: one call per change).
  useEffect(() => {
    const el = surface.current;
    if (!el || !showing || tab === null) return;
    let placed = rectOf(el);
    let frame = requestAnimationFrame(function follow() {
      const at = rectOf(el);
      if (!sameRect(at, placed)) {
        placed = at;
        placeLatest(project, tab, at);
      }
      frame = requestAnimationFrame(follow);
    });
    return () => cancelAnimationFrame(frame);
  }, [showing, project, tab]);

  const go = (e: FormEvent) => {
    e.preventDefault();
    const address = previewAddress(typed);
    if (address === null) {
      setRefused("Give an http or https address, such as http://localhost:5173, or a file, such as C:\\pages\\index.html");
      return;
    }
    setRefused(null);
    // With no tab, in the store's queue: a second Go before the first's tab comes opens no other.
    if (tab === null) useHive.getState().openInPreview(address);
    else void setPreviewTabUrl(project, tab, address);
  };

  const cap = view?.cap ?? 8;
  const full = (view?.tabs.length ?? 0) >= cap;
  const newTab = () => {
    void newPreviewTab(project).then((opened) => opened && field.current?.focus());
  };

  // In the pane's order: a show of this tab still on its way would make its page again after the
  // close, for a tab core no longer holds (review F9, as RV2 for a show and a hide).
  const closeTab = (id: number) => void inOrder(() => closePreviewTab(project, id));

  // The close button closes the project's pages, keeping its tabs (decided 2026-10-28); going
  // elsewhere only hides them.
  const close = () => {
    void inOrder(() => ipc().previewClose(project));
    setPreviewOpen(false);
  };

  return (
    <section className="side-pane preview" aria-label="Preview" style={{ "--preview-width": `${width / 10}%` } as CSSProperties}>
      <PreviewGrip width={width} onDrag={setDragged} />
      <div className="preview-tabs" role="tablist" aria-label="Preview tabs">
        {view?.tabs.map((t) => (
          <div key={t.id} className={`preview-tab${t.id === tab ? " on" : ""}`}>
            <Tip text={t.url || "New tab"}>
              <button
                type="button"
                role="tab"
                aria-selected={t.id === tab}
                className="preview-tab-name"
                onClick={() => t.id !== tab && void switchPreviewTab(project, t.id)}
                onAuxClick={(e) => e.button === 1 && closeTab(t.id)}
              >
                {tabLabel(t, titles?.[t.id])}
              </button>
            </Tip>
            <Tip text="Close this tab">
              <button
                type="button"
                className="preview-tab-close"
                aria-label={`Close ${tabLabel(t, titles?.[t.id])}`}
                onClick={() => closeTab(t.id)}
              >
                ×
              </button>
            </Tip>
          </div>
        ))}
        <Tip text={full ? `This project's preview holds ${cap} tabs, its most` : "New tab"}>
          <button type="button" className="preview-tab-new" aria-label="New tab" disabled={full} onClick={newTab}>
            +
          </button>
        </Tip>
      </div>
      <form className="preview-bar" onSubmit={go}>
        <Tip text="Back">
          <button type="button" className="icon-button" aria-label="Back" disabled={!showing} onClick={() => tab !== null && void inOrder(() => ipc().previewGo(project, tab, "back"))}>
            ‹
          </button>
        </Tip>
        <Tip text="Forward">
          <button type="button" className="icon-button" aria-label="Forward" disabled={!showing} onClick={() => tab !== null && void inOrder(() => ipc().previewGo(project, tab, "forward"))}>
            ›
          </button>
        </Tip>
        <Tip text="Reload">
          <button type="button" className="icon-button" aria-label="Reload" disabled={!showing} onClick={() => tab !== null && void inOrder(() => ipc().previewGo(project, tab, "reload"))}>
            ↻
          </button>
        </Tip>
        <input
          ref={field}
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
        {tab !== null && viewports?.[tab] && (
          <span className="preview-viewport">
            <span className="mono" aria-label="Page size">{`${viewports[tab].width} x ${viewports[tab].height}`}</span>
            <Tip text="A session laid this page out at this size, scaled to fit. Reset to the pane's own size">
              <button type="button" className="icon-button" aria-label="Reset the page size" onClick={() =>
                  void ipc()
                    .previewViewportReset(project, tab)
                    .then(
                      () => setSizeProblem(null),
                      (e: unknown) => setSizeProblem(String(e)),
                    )
                }
              >
                ×
              </button>
            </Tip>
          </span>
        )}
        <Tip text="The page as a session reads it in markdown, with its headings beside it">
          <button type="button" className="button" aria-pressed={asMarkdown} disabled={kept === null} onClick={() => setAsMarkdown(!asMarkdown)}>
            Markdown
          </button>
        </Tip>
        <button type="button" className="button" disabled={kept === null} onClick={() => kept && openLink(kept)}>
          Open in browser
        </button>
        <Tip text="Close the preview">
          <button type="button" className="icon-button" aria-label="Close the preview" onClick={close}>
            ×
          </button>
        </Tip>
      </form>
      {refused && <p className="preview-refused" role="alert">{refused}</p>}
      {sizeProblem && <p className="preview-refused" role="alert">{sizeProblem}</p>}
      <div ref={surface} className="preview-surface">
        {kept === null && <p className="preview-empty">Type an address above to preview it here. Each project remembers its tabs.</p>}
        {asMarkdown && kept !== null && tab !== null && <MarkdownView key={`${tab} ${kept}`} project={project} tab={tab} />}
      </div>
    </section>
  );
}

type Reading = { kind: "reading" } | { kind: "read"; page: PageMarkdown } | { kind: "failed"; why: string };

/**
 * The page as markdown (7b.47, t679, the user's item of 2026-12-05 and choice of 2026-12-08): the
 * markdown a session's `read_page` with `format: "markdown"` gets, rendered, or as its text with
 * Source, and the page's headings down the side, each going to its heading. Read when it opens and
 * on Read again; a new address or tab reads anew (its key).
 */
function MarkdownView({ project, tab }: { project: string; tab: number }) {
  const [reading, setReading] = useState<Reading>({ kind: "reading" });
  const [source, setSource] = useState(false);
  const [round, setRound] = useState(0);
  const body = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let gone = false;
    ipc()
      .previewMarkdown(project, tab)
      .then((page) => !gone && setReading({ kind: "read", page }))
      .catch((e: unknown) => !gone && setReading({ kind: "failed", why: errorText(e) }));
    return () => {
      gone = true;
    };
  }, [project, tab, round]);
  // The nth heading drawn, in the same order as the outline lists them.
  const goTo = (n: number) => {
    const heads = body.current?.querySelectorAll("h1, h2, h3, h4, h5, h6");
    heads?.[n]?.scrollIntoView({ block: "start" });
  };
  const page = reading.kind === "read" ? reading.page : null;
  return (
    <section className="preview-markdown" aria-label="The page as markdown">
      <div className="preview-markdown-bar">
        <button type="button" className="button bare" aria-pressed={source} disabled={page === null} onClick={() => setSource(!source)}>
          Source
        </button>
        <button
          type="button"
          className="button bare"
          onClick={() => {
            setReading({ kind: "reading" });
            setRound(round + 1);
          }}
        >
          Read again
        </button>
        {page && <span className="preview-markdown-size mono">{`${Array.from(page.markdown).length.toLocaleString("en-US")} characters${page.cut ? ", cut" : ""}`}</span>}
      </div>
      {reading.kind === "reading" && <p className="preview-empty">Reading the page{"\u2026"}</p>}
      {reading.kind === "failed" && (
        <p className="preview-refused" role="alert">
          {`The page could not be read: ${reading.why}`}
        </p>
      )}
      {page && (
        <div className="preview-markdown-room">
          <nav className="preview-markdown-outline" aria-label="Headings">
            {page.heads.length === 0 ? (
              <p className="preview-empty">No headings</p>
            ) : (
              <ul>
                {page.heads.map((h, i) => (
                  <li key={h.id} style={{ paddingLeft: `${(h.level - 1) * 12}px` }}>
                    <button type="button" className="preview-markdown-head" disabled={source} title={h.text} onClick={() => goTo(i)}>
                      {h.text}
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </nav>
          <div ref={body} className="preview-markdown-body">
            {page.markdown === "" ? (
              <p className="preview-empty">The page has no text to read.</p>
            ) : source ? (
              <pre className="preview-markdown-source mono">{page.markdown}</pre>
            ) : (
              <Markdown text={page.markdown} />
            )}
          </div>
        </div>
      )}
    </section>
  );
}
