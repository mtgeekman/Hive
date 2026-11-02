import { useHive } from "../store";

/**
 * What the user should know before trusting the view: an untested CLI version (dismissible for
 * the run), a CLI that is not logged in (until a later check passes), and problems with the
 * layout, settings or notes file or a save (dismissible for the run through core), loading, or
 * the last command.
 */
export function Banners() {
  const cli = useHive((s) => s.cli);
  const versionDismissed = useHive((s) => s.versionDismissed);
  const layoutNotice = useHive((s) => s.overview?.layoutNotice ?? null);
  const loadError = useHive((s) => s.loadError);
  const error = useHive((s) => s.error);
  const dismissVersion = useHive((s) => s.dismissVersion);
  const dismissError = useHive((s) => s.dismissError);
  const dismissNotice = useHive((s) => s.dismissNotice);
  const goalNotice = useHive((s) => s.goalNotice);
  const dismissGoalNotice = useHive((s) => s.dismissGoalNotice);

  const version = cli.version;
  const login = cli.login;
  return (
    <div className="banners">
      {loadError !== null && (
        <div className="banner error" role="alert">
          <span className="message">Hive could not read the projects: {loadError}</span>
        </div>
      )}
      {login.kind === "loggedOut" && (
        <div className="banner" role="alert">
          <span className="message">
            The Claude Code CLI is not logged in, so its sessions cannot run. Run{" "}
            <code>claude auth login</code> in a terminal; Hive checks again when its window regains
            focus.
          </span>
        </div>
      )}
      {login.kind === "unavailable" && (
        <div className="banner error" role="alert">
          <span className="message">Hive could not check the CLI&apos;s login: {login.reason}</span>
        </div>
      )}
      {!versionDismissed && version.kind === "untested" && (
        <div className="banner" role="status">
          <span className="message">
            Claude Code {version.version} is not a version Hive was tested on (tested:{" "}
            {version.tested.join(", ")}). Hive still runs; something may not work.
          </span>
          <button type="button" onClick={dismissVersion}>
            Dismiss
          </button>
        </div>
      )}
      {!versionDismissed && version.kind === "unavailable" && (
        <div className="banner error" role="status">
          <span className="message">Hive could not check the Claude Code version: {version.reason}</span>
          <button type="button" onClick={dismissVersion}>
            Dismiss
          </button>
        </div>
      )}
      {goalNotice !== null && (
        <div className="banner" role="status">
          <span className="message">{goalNotice}</span>
          <button type="button" onClick={dismissGoalNotice}>
            Dismiss
          </button>
        </div>
      )}
      {layoutNotice !== null && (
        <div className="banner" role="status">
          <span className="message">{layoutNotice}</span>
          <button type="button" onClick={() => void dismissNotice(layoutNotice)}>
            Dismiss
          </button>
        </div>
      )}
      {error !== null && (
        <div className="banner error" role="alert">
          <span className="message">{error}</span>
          <button type="button" onClick={dismissError}>
            Dismiss
          </button>
        </div>
      )}
    </div>
  );
}
