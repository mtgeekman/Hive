// The session's Always allow in the right panel (7b.6 review finding 2, decided 2026-10-28): a
// site card's third answer lets the session's preview tools open any site but a closed one (your
// Anthropic account's), kept across restarts by session id in Hive's settings. The row shows only
// while it is on, and Stop takes it back: from then on the first visit to each host asks again.

import { useHive } from "../store";

export function SitesFact({ session }: { session: string }) {
  const open = useHive((s) => s.settings?.openSites?.includes(session) ?? false);
  const setOpenSite = useHive((s) => s.setOpenSite);
  if (!open) return null;
  return (
    <>
      <dt>Preview sites</dt>
      <dd className="remote-fact">
        <span className="remote-state" title="All but your Anthropic account's sites, which no session's preview tools act on">
          Any site, always
        </span>
        <button
          type="button"
          className="panel-link"
          title="Ask again before the preview opens a site not on this computer"
          onClick={() => void setOpenSite(session, false)}
        >
          Stop
        </button>
      </dd>
    </>
  );
}
