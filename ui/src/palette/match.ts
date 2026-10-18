// Ctrl K's matcher: the query's letters must appear in order in the text, ignoring case. A match
// scores higher when it starts the text or a word and when its letters run together; about 360
// projects and sessions are matched on each keystroke, so a scan per entry is fine.

/** The match's score, or `null` when the text does not contain the query's letters in order. */
export function score(query: string, text: string): number | null {
  const q = [...query.trim().toLowerCase()].filter((ch) => ch !== " ");
  if (q.length === 0) return 0;
  const t = text.toLowerCase();
  // Greedy from each place the first letter appears, so "hive" finds the word in "the hive"
  // rather than starting at the "h" of "the".
  let best: number | null = null;
  for (let start = t.indexOf(q[0]!); start >= 0; start = t.indexOf(q[0]!, start + 1)) {
    const s = greedy(q, t, start);
    if (s === null) break;
    if (best === null || s > best) best = s;
  }
  // Shorter texts win among equal matches.
  return best === null ? null : best - t.length / 1000;
}

function greedy(q: string[], t: string, start: number): number | null {
  let total = 0;
  let from = start;
  let previous = -2;
  for (const ch of q) {
    const at = t.indexOf(ch, from);
    if (at < 0) return null;
    let points = 1;
    if (at === previous + 1) points += 3;
    if (at === 0) points += 4;
    else if (/[\s\-_/\\.:]/.test(t[at - 1] ?? "")) points += 2;
    total += points;
    previous = at;
    from = at + 1;
  }
  return total;
}

export type Ranked<T> = { item: T; score: number };

/** The items whose best field matches, best first; at most `limit`. */
export function rank<T>(query: string, items: T[], fields: (item: T) => (string | null)[], limit: number): T[] {
  const ranked: Ranked<T>[] = [];
  for (const item of items) {
    let best: number | null = null;
    for (const field of fields(item)) {
      if (!field) continue;
      const s = score(query, field);
      if (s !== null && (best === null || s > best)) best = s;
    }
    if (best !== null) ranked.push({ item, score: best });
  }
  ranked.sort((a, b) => b.score - a.score);
  return ranked.slice(0, limit).map((r) => r.item);
}
