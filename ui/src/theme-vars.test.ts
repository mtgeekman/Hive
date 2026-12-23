// Every custom property the styles read is defined somewhere (7b.50: `--accent` never was, so three
// selected buttons kept the browser's own border colour with nothing said). One set from a
// component's own `style` counts, and so does one read with a fallback.
import { expect, test } from "vitest";

const styles = import.meta.glob<string>("./**/*.css", { query: "?raw", import: "default", eager: true });
const code = import.meta.glob<string>("./**/*.{ts,tsx}", { query: "?raw", import: "default", eager: true });

test("the styles read no custom property that nothing sets", () => {
  const css = Object.values(styles).join("\n");
  const set = new Set([...css.matchAll(/(--[\w-]+)\s*:/g)].map((m) => m[1]));
  for (const text of Object.values(code)) for (const m of text.matchAll(/["'`](--[\w-]+)["'`]/g)) set.add(m[1]);
  const read = [...css.matchAll(/var\(\s*(--[\w-]+)\s*\)/g)].map((m) => m[1]);
  expect(read.length).toBeGreaterThan(100);
  expect([...new Set(read)].filter((name) => !set.has(name))).toEqual([]);
});
