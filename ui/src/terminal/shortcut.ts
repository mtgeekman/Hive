// The terminal dock's key as a setting (Phase 7b.6, item 35, decided 2026-10-28): a combination
// the user presses on the settings page, written as core keeps it, `Ctrl+Alt+Shift+<code>` with
// the key named by `KeyboardEvent.code`. Core decides which combinations may be kept
// (`settings::key_problem`); this file only reads, writes and names them.

import { TERMINAL_KEY, type Settings } from "../generated/core";

/** The combination that opens and closes the dock: the one chosen, or Ctrl+`. */
export function terminalKey(settings: Settings | null): string {
  return settings?.terminalKey ?? TERMINAL_KEY;
}

/** The combination a key press makes, or `null` for a modifier pressed alone. */
export function comboOf(e: KeyboardEvent): string | null {
  if (/^(Control|Alt|Shift|Meta|OS)/.test(e.code) || e.code === "") return null;
  const held = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift"].filter(Boolean);
  return [...held, e.code].join("+");
}

/** Whether a key press is `combo`, with exactly its modifiers held (and never the Windows key). */
export function matches(e: KeyboardEvent, combo: string): boolean {
  return !e.metaKey && comboOf(e) === combo;
}

const PUNCTUATION: Record<string, string> = {
  Backquote: "`",
  Minus: "-",
  Equal: "=",
  BracketLeft: "[",
  BracketRight: "]",
  Backslash: "\\",
  Semicolon: ";",
  Quote: "'",
  Comma: ",",
  Period: ".",
  Slash: "/",
};

/** A combination as a person reads it: `Ctrl+Backquote` is "Ctrl+`", `Alt+KeyJ` "Alt+J". */
export function keyLabel(combo: string): string {
  const parts = combo.split("+");
  const code = parts.pop() ?? "";
  const key = PUNCTUATION[code] ?? code.replace(/^(Key|Digit)/, "");
  return [...parts, key].join("+");
}
