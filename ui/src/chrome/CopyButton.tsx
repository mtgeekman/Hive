// A button that copies text, saying for a moment that it did, or that it could not: the clipboard
// can refuse a write, and a webview may have none (Phase 7b.11, item 80).

import { useEffect, useState } from "react";

/** How long the button says how the copy went. */
const HOLD_MS = 1500;

export function CopyButton({
  text,
  label = "Copy",
  className,
  ariaLabel,
  holdMs = HOLD_MS,
}: {
  /** What to copy; `null` while there is nothing to, which disables the button. */
  text: string | null;
  label?: string;
  className: string;
  /** What a reader hears, when the word shown does not say enough. */
  ariaLabel?: string;
  holdMs?: number;
}) {
  const [word, setWord] = useState<string | null>(null);
  useEffect(() => {
    if (word === null) return;
    const timer = setTimeout(() => setWord(null), holdMs);
    return () => clearTimeout(timer);
  }, [word, holdMs]);
  const copy = () => {
    if (text === null) return;
    const wrote = navigator.clipboard?.writeText(text) ?? Promise.reject(new Error("no clipboard"));
    wrote.then(
      () => setWord("Copied"),
      () => setWord("Could not copy"),
    );
  };
  return (
    <button type="button" className={className} aria-label={ariaLabel} disabled={text === null} onClick={copy}>
      {word ?? label}
    </button>
  );
}
