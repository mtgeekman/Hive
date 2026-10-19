// The project rail beside the chat: every visible project as a small hex in its activity fade,
// the most recently active first, the one showing ringed in honey. A click opens that project's
// latest session, as a tile click does in the Hive view.

import { useNow } from "../clock";
import { freshness, tint } from "../hive/fade";
import { useHive } from "../store";
import { shortName } from "./format";

export function Rail({ current }: { current: string }) {
  const tiles = useHive((s) => s.overview?.tiles);
  const openProject = useHive((s) => s.openProject);
  const now = useNow();
  const ordered = [...(tiles ?? [])].sort((a, b) => b.lastActiveMs - a.lastActiveMs);
  return (
    <nav className="rail" aria-label="Projects">
      {ordered.map((tile) => {
        const colors = tint(tile.hue, freshness(tile.lastActiveMs, now));
        const here = tile.key === current;
        return (
          <button
            key={tile.key}
            type="button"
            className={`rail-hex hex${here ? " current" : ""}`}
            style={{ background: here ? "var(--honey)" : colors.rim }}
            aria-label={here ? `${tile.name} (current project)` : tile.name}
            aria-current={here ? "true" : undefined}
            title={tile.name}
            onClick={() => openProject(tile.key)}
          >
            <span className="rail-fill hex" style={{ background: colors.fill }}>
              {shortName(tile.name)}
            </span>
          </button>
        );
      })}
    </nav>
  );
}
