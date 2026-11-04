// A project's name and place (Phase 7b.19): a name of the user's choosing in place of its folder's
// (item 179), and showing it inside another project as a sub-project (item 178). Core keeps both in
// Hive's layout file; the folder and the CLI's data are untouched.

import { useEffect, useMemo, useRef, useState } from "react";
import { ALIAS_MAX, type Tile } from "../generated/core";
import { score } from "../palette/match";
import { useHive } from "../store";

export function ProjectDialog() {
  const asked = useHive((s) => s.projectDialog);
  const tiles = useHive((s) => s.overview?.tiles);
  const tile = asked ? tiles?.find((t) => t.key === asked.key) : undefined;
  if (!asked || !tile || !tiles) return null;
  return asked.kind === "rename" ? <Rename tile={tile} /> : <Place tile={tile} tiles={tiles} />;
}

function Frame({ title, children }: { title: string; children: React.ReactNode }) {
  const close = useHive((s) => s.closeProjectDialog);
  return (
    <div className="dialog-backdrop">
      <section className="dialog commands-dialog project-dialog" role="dialog" aria-modal="true" aria-label={title}>
        <div className="commands-head">
          <h2>{title}</h2>
          <button type="button" className="button commands-close" onClick={close}>
            Close <kbd>Esc</kbd>
          </button>
        </div>
        {children}
      </section>
    </div>
  );
}

/** The folder's own name: the last part of its path, as core names a project with no alias. */
function folderName(tile: Tile): string {
  return tile.path?.split(/[\\/]/).filter(Boolean).pop() ?? tile.key;
}

function Rename({ tile }: { tile: Tile }) {
  const close = useHive((s) => s.closeProjectDialog);
  const setAlias = useHive((s) => s.setAlias);
  const [name, setName] = useState(tile.alias ?? tile.name);
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => field.current?.select(), []);
  const save = (alias: string | null) => void setAlias(tile.key, alias).then((ok) => ok && close());
  const long = [...name.trim()].length > ALIAS_MAX;
  return (
    <Frame title={`Rename ${tile.name}`}>
      <form
        className="project-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (!long) save(name.trim() === "" ? null : name);
        }}
      >
        <input
          ref={field}
          className="field"
          aria-label="The project's name"
          value={name}
          maxLength={ALIAS_MAX * 2}
          onChange={(e) => setName(e.target.value)}
        />
        <p className="claude-md-note">
          Only Hive shows this name. The folder, {tile.path ?? folderName(tile)}, keeps its own.
          {long && ` A name is at most ${ALIAS_MAX} characters.`}
        </p>
        <div className="card-actions">
          {tile.alias !== null && (
            <button type="button" className="button" onClick={() => save(null)}>
              Use the folder's name, {folderName(tile)}
            </button>
          )}
          <button type="button" className="button" onClick={close}>
            Cancel
          </button>
          <button type="submit" className="button accent" disabled={long}>
            Save
          </button>
        </div>
      </form>
    </Frame>
  );
}

/** Where a project can go as a sub-project: a project of its own, not itself. */
export function placesFor(tile: Tile, tiles: Tile[]): Tile[] {
  return tiles.filter((t) => t.key !== tile.key && !t.parent).sort((a, b) => a.name.localeCompare(b.name));
}

function Place({ tile, tiles }: { tile: Tile; tiles: Tile[] }) {
  const close = useHive((s) => s.closeProjectDialog);
  const setParent = useHive((s) => s.setParent);
  const [filter, setFilter] = useState("");
  const holds = tiles.filter((t) => t.parent === tile.key);
  const parent = tile.parent === null ? undefined : tiles.find((t) => t.key === tile.parent);
  const places = useMemo(() => {
    const all = placesFor(tile, tiles);
    return filter.trim() === "" ? all : all.filter((t) => score(filter, t.name) !== null);
  }, [tile, tiles, filter]);
  const go = (key: string | null) => void setParent(tile.key, key).then((ok) => ok && close());
  return (
    <Frame title={`Place ${tile.name}`}>
      {holds.length > 0 ? (
        <p className="claude-md-note">
          {tile.name} holds {holds.map((t) => t.name).join(", ")}, so it cannot go inside another project. A sub-project holds none of its own.
        </p>
      ) : (
        <>
          <p className="claude-md-note">
            A sub-project shows inside its project's tile and under it in the rail, and keeps its own sessions.
          </p>
          {parent && (
            <div className="card-actions">
              <span className="claude-md-ask">Inside {parent.name} now.</span>
              <button type="button" className="button" onClick={() => go(null)}>
                Take it out of {parent.name}
              </button>
            </div>
          )}
          <input
            className="field"
            type="search"
            aria-label="Filter projects"
            placeholder="Filter projects"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          />
          <ul className="project-places" aria-label="Projects it can go inside">
            {places.map((t) => (
              <li key={t.key}>
                <button type="button" className="button" disabled={t.key === tile.parent} onClick={() => go(t.key)}>
                  {t.name}
                  <span className="cleanup-ago mono"> {t.path ?? ""}</span>
                </button>
              </li>
            ))}
          </ul>
          {places.length === 0 && <p className="notes-empty">No project matches.</p>}
        </>
      )}
    </Frame>
  );
}
