// Images Antigravity made for a session (7b.38, the spec's amendment of 2026-12-03). agy's image
// generator saves its image in its own folder for the session and sends none in its messages, so a
// reply that names one there shows it under its text: core reads it by the session's id and the
// file's bare name, never a path from the reply. A click shows it larger, and again smaller.

import { useEffect, useState } from "react";
import { errorText, ipc } from "../ipc";

/** The images in session `session`'s own folder a reply's text names, by file name, each once. */
export function agyImageNames(session: string, text: string): string[] {
  const id = session.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const named = new RegExp(`antigravity-cli[\\\\/]brain[\\\\/]${id}[\\\\/]([A-Za-z0-9._-]+\\.(?:png|jpe?g|gif|webp))`, "gi");
  const names: string[] = [];
  for (const match of text.matchAll(named)) {
    const name = match[1]!;
    if (!names.includes(name)) names.push(name);
  }
  return names;
}

function AgyImage({ session, name }: { session: string; name: string }) {
  const [src, setSrc] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [large, setLarge] = useState(false);
  useEffect(() => {
    let current = true;
    ipc()
      .agyImage(session, name)
      .then(
        (read) => current && setSrc(read),
        (e: unknown) => current && setProblem(errorText(e)),
      );
    return () => {
      current = false;
    };
  }, [session, name]);
  if (problem) return <div className="note-row">{`${name} could not be shown: ${problem}`}</div>;
  return (
    <button type="button" className={`agy-image${large ? " large" : ""}`} aria-label={large ? `Show ${name} smaller` : `Show ${name} larger`} aria-pressed={large} onClick={() => setLarge(!large)}>
      {src ? <img src={src} alt={name} /> : <span className="thumb-note">Image…</span>}
    </button>
  );
}

/** The images a reply names in its Antigravity session's own folder, under its text. */
export function AgyImages({ session, text }: { session: string; text: string }) {
  const names = agyImageNames(session, text);
  if (names.length === 0) return null;
  return (
    <div className="agy-images">
      {names.map((name) => (
        <AgyImage key={name} session={session} name={name} />
      ))}
    </div>
  );
}
