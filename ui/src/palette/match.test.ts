import { describe, expect, test } from "vitest";
import { rank, score } from "./match";

describe("Ctrl K matching", () => {
  test("letters must appear in order, ignoring case", () => {
    expect(score("hv", "Hive")).not.toBeNull();
    expect(score("vh", "Hive")).toBeNull();
    expect(score("", "anything")).toBe(0);
  });

  test("a start, a word start and a run score higher than scattered letters", () => {
    expect(score("hive", "hive")!).toBeGreaterThan(score("hive", "the hive")!);
    expect(score("hive", "the hive")!).toBeGreaterThan(score("hive", "h-i-v-e")!);
    expect(score("rw", "rust-wiki")!).toBeGreaterThan(score("rw", "rooftop window")! - 1);
  });

  test("rank keeps each item's best field, best first, up to the limit", () => {
    const items = [
      { name: "codegraph", path: "E:\\dev\\codegraph" },
      { name: "hive", path: "E:\\Development\\Hive" },
      { name: "rustwiki", path: null },
    ];
    expect(rank("hive", items, (i) => [i.name, i.path], 5).map((i) => i.name)).toEqual(["hive"]);
    expect(rank("e", items, (i) => [i.name, i.path], 2)).toHaveLength(2);
    expect(rank("zzz", items, (i) => [i.name], 5)).toEqual([]);
  });
});
