// When Hive suggests compacting a session (item 192, decided 2026-11-04): past the context size the
// user set in Settings, the Context row's Compact stands out and the session's tab is marked. A
// suggestion only; Hive compacts by itself only through auto compact while idle, at its own marks
// (7b.47, t721). It holds while the newest reply's context is
// past the mark, so it is shown once and goes when the session compacts, with nothing to dismiss.

/** Whether a session whose newest reply was given `context` tokens is past the mark `at`. */
export function compactSuggested(context: number | null | undefined, at: number | null | undefined): boolean {
  return at != null && context != null && context >= at;
}

/** The mark in words: "400k". */
export function compactMark(at: number): string {
  return at >= 1_000_000 && at % 100_000 === 0 ? `${at / 1_000_000}M` : `${Math.round(at / 1000)}k`;
}
