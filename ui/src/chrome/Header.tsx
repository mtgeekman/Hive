import { Tip } from "./Tip";
import { useHive } from "../store";
import { authChip } from "./auth";
import { InboxButton } from "./Inbox";
import { AgyUsageBars, CodexUsageBars, Usage } from "./Usage";

function Logo() {
  return (
    <svg width="26" height="30" viewBox="0 0 26 30" aria-hidden="true">
      <path d="M13 1.5 L24.5 8 L24.5 22 L13 28.5 L1.5 22 L1.5 8 Z" fill="none" stroke="var(--honey)" strokeWidth="2" />
      <path d="M13 9.5 L18 12.4 L18 17.6 L13 20.5 L8 17.6 L8 12.4 Z" fill="var(--honey)" />
    </svg>
  );
}

function plural(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** The header: home, the search box that opens Ctrl K, and the status chips, the last naming
 * what Hive's sessions bill. */
export function Header() {
  const live = useHive((s) => s.overview?.live);
  const sideJobs = useHive((s) => s.sideJobs);
  const waiting = useHive((s) => s.waiting);
  const back = useHive((s) => s.back);
  const openPalette = useHive((s) => s.setPaletteOpen);
  const openSettings = useHive((s) => s.setSettingsOpen);
  const openSession = useHive((s) => s.openSession);
  const auth = authChip(useHive((s) => s.cli.login));

  return (
    <header className="header">
      <Tip text="Back to the hive">
        <button type="button" className="logo" aria-label="Hive, all projects" onClick={back}>
          <Logo />
          <span>Hive</span>
        </button>
      </Tip>
      <button type="button" className="search-trigger" onClick={() => openPalette(true)}>
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
          <circle cx="11" cy="11" r="7" />
          <path d="M20 20l-3.5-3.5" />
        </svg>
        <span className="placeholder">Jump to a project or session</span>
        <kbd>Ctrl K</kbd>
      </button>
      <div className="chips">
        {live && live.sessions !== null && (
          <span className="chip" title={`${live.busy} busy`}>
            <span className={`live-dot${live.busy > 0 ? " pulse" : ""}`} />
            {plural(live.sessions, "live session", "live sessions")}
          </span>
        )}
        {live && live.sessions === null && live.unavailable !== null && (
          <span className="chip unknown" title={live.unavailable}>
            Live status unknown
          </span>
        )}
        {sideJobs > 0 && (
          <Tip text="Side jobs running across your sessions">
            <span className="chip">
              <span className="side-job" />
              {plural(sideJobs, "side job", "side jobs")}
            </span>
          </Tip>
        )}
        {waiting.length > 0 && (
          <Tip text="Go to the session waiting on you">
            <button
              type="button"
              className="chip needs-you"
              onClick={() => openSession(waiting[0]!.project, waiting[0]!.session)}
            >
              <span className="dot" />
              {waiting.length} needs you
            </button>
          </Tip>
        )}
        <InboxButton />
        <Usage />
        <CodexUsageBars />
        <AgyUsageBars />
        {auth && (
          <span className={`chip auth${auth.key ? " key" : ""}`} title={auth.title}>
            {auth.label}
          </span>
        )}
        <Tip text="Settings">
          <button type="button" className="chip settings-trigger" aria-label="Settings" onClick={() => openSettings(true)}>
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <circle cx="12" cy="12" r="3" />
              <path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z" />
            </svg>
          </button>
        </Tip>
      </div>
    </header>
  );
}
