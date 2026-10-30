// Searching the session in view (Phase 7b.4, enhancement session-search): Ctrl+F opens a bar above
// the composer. Core searches what the chat shows of every item read, not only the rows drawn
// (the chat draws the rows near the viewport, and loads earlier ones on demand), so WebView2's
// own find bar never opens. The newest match shows first; Enter goes to the next and Shift+Enter
// to the one before; the conversation scrolls to each, loading what lies between when it is far
// above. Esc closes the bar, after anything over the window and before the sheet.

import { useEffect, useRef, useState } from "react";
import { Tip } from "../chrome/Tip";
import { useHive } from "../store";

/** How long after the last keystroke the search runs. */
export const FIND_AFTER_MS = 200;
/** How long after the session last grew a search open on it runs again. */
const AGAIN_AFTER_MS = 500;

/** The bar, while a search of `session` is open: its words start afresh each time (review RV6). */
export function SearchBar({ session }: { session: string }) {
  const open = useHive((s) => s.search?.session === session);
  return open ? <Bar key={session} session={session} /> : null;
}

function Bar({ session }: { session: string }) {
  const search = useHive((s) => (s.search?.session === session ? s.search : null));
  const findText = useHive((s) => s.findText);
  const stepSearch = useHive((s) => s.stepSearch);
  const closeSearch = useHive((s) => s.closeSearch);
  const last = useHive((s) => s.sessions[session]?.items.at(-1)?.id ?? null);
  const [query, setQuery] = useState(search?.query ?? "");
  const input = useRef<HTMLInputElement>(null);
  const waiting = useRef<ReturnType<typeof setTimeout> | null>(null);

  // Each Ctrl+F takes the focus, the words selected to type over.
  const asked = search?.asked ?? 0;
  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, [asked]);

  // The session grew at its end (a live turn): what it finds may have changed. Pages loaded above
  // change nothing: core searched everything read, loaded here or not.
  useEffect(() => {
    const now = useHive.getState().search;
    if (now?.session !== session || !now.query) return;
    const again = setTimeout(() => void findText(now.query), AGAIN_AFTER_MS);
    return () => clearTimeout(again);
  }, [last, session, findText]);

  useEffect(
    () => () => {
      if (waiting.current) clearTimeout(waiting.current);
    },
    [],
  );

  if (!search) return null;
  const type = (value: string) => {
    setQuery(value);
    if (waiting.current) clearTimeout(waiting.current);
    waiting.current = setTimeout(() => {
      waiting.current = null;
      void findText(value);
    }, FIND_AFTER_MS);
  };
  /** Enter: the words typed are searched first if the search has not run for them yet. */
  const go = (by: 1 | -1) => {
    if (waiting.current || query !== search.query) {
      if (waiting.current) clearTimeout(waiting.current);
      waiting.current = null;
      void findText(query);
      return;
    }
    stepSearch(by);
  };

  const hit = search.current >= 0 ? search.hits[search.current] : undefined;
  const status = !search.query
    ? ""
    : search.total === 0
      ? "No matches"
      : `${search.current + 1} of ${search.total}${search.total > search.hits.length ? ` (the first ${search.hits.length} shown)` : ""}`;
  return (
    <div className="search-bar" role="search" aria-label="Search this session">
      <div className="search-row">
        <input
          ref={input}
          type="search"
          className="search-input"
          aria-label="Search this session"
          placeholder="Search this session"
          value={query}
          spellCheck={false}
          onChange={(e) => type(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              go(e.shiftKey ? -1 : 1);
            }
          }}
        />
        <span className="search-count" role="status">
          {status}
          {search.query && !search.complete ? " · reading earlier messages" : ""}
        </span>
        <Tip text="Previous match (Shift+Enter)">
          <button type="button" className="search-step" aria-label="Previous match" disabled={search.hits.length === 0} onClick={() => stepSearch(-1)}>
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M6 15l6-6 6 6" />
            </svg>
          </button>
        </Tip>
        <Tip text="Next match (Enter)">
          <button type="button" className="search-step" aria-label="Next match" disabled={search.hits.length === 0} onClick={() => stepSearch(1)}>
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M6 9l6 6 6-6" />
            </svg>
          </button>
        </Tip>
        <Tip text="Close (Esc)">
          <button type="button" className="search-step" aria-label="Close search" onClick={closeSearch}>
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
              <path d="M6 6l12 12M18 6L6 18" />
            </svg>
          </button>
        </Tip>
      </div>
      {hit && (
        <div className="search-snippet" aria-label="This match">
          {hit.before}
          <mark>{hit.found}</mark>
          {hit.after}
        </div>
      )}
    </div>
  );
}
