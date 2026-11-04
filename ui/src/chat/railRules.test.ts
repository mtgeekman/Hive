import { describe, expect, test } from "vitest";
import type { Tile } from "../generated/core";
import { CODE_MAX, keepPlaces, railCodes as codesOf, railSections } from "./railRules";

/** Codes for projects named `names`, keyed by their place. */
const railCodes = (names: string[]) => codesOf(names.map((name, i) => ({ key: `E:\\${String(i).padStart(3, "0")}`, name })));

describe("a project's code on the closed rail", () => {
  test("is every word's initial, else a one-word name's first two letters, in capitals", () => {
    expect(railCodes(["GitMeteor", "votv-vr", "hermes_agent", "hive"])).toEqual(["GM", "VV", "HA", "HI"]);
  });

  test("tells apart the names the user could not (decided 2026-10-24)", () => {
    expect(railCodes(["Votv-vr-compat", "Vintage-Story-Mod-Manager", "Vintage-Story-Virtual-Reality"])).toEqual(["VVC", "VSMM", "VSVR"]);
  });

  test("takes more of the last word while two clash, up to the most letters", () => {
    expect(railCodes(["my-app", "my-api", "atlas"])).toEqual(["MAPP", "MAPI", "AT"]);
    // Still the same at four letters: the last is the first letter where they differ.
    expect(railCodes(["atlas", "atlantis"])).toEqual(["ATLS", "ATLN"]);
    // A clash only lengthens the codes in it.
    const [a, b, c] = railCodes(["beacon", "beta", "cinder"]);
    expect([a, b, c]).toEqual(["BEA", "BET", "CI"]);
  });

  test("is at most four letters, numbered when the names are the same", () => {
    expect(railCodes(["a-b-c-d-e", "one-two-three-four-five"]).every((c) => c.length <= CODE_MAX)).toBe(true);
    expect(railCodes(["hive", "Hive", "atlas"])).toEqual(["HIV1", "HIV2", "AT"]);
  });

  test("of a name with no letters in words keeps what there is", () => {
    expect(railCodes(["--", "x"])).toEqual(["--", "X"]);
  });
});

function tile(name: string, lastActiveMs: number, live = 0): Tile {
  return { key: `E:\\${name}`, name, alias: null, parent: null, path: null, cell: { q: 0, r: 0 }, hue: 0, lastActiveMs, sessions: [], live, busy: 0, unsaved: 0 };
}

const names = (tiles: Tile[]) => tiles.map((t) => t.name);

describe("the rail's sections", () => {
  // Out of activity order: the sections sort it.
  const tiles = [tile("new", 50), tile("waits", 5), tile("mid", 30), tile("pinned", 40), tile("live-old", 10, 1)];

  test("are the pinned in the order pinned, then the live, then the rest, each by activity", () => {
    const s = railSections(tiles, ["E:\\pinned", "E:\\mid"], new Set(["E:\\waits"]));
    expect(names(s.pinned)).toEqual(["pinned", "mid"]);
    expect(names(s.live)).toEqual(["live-old", "waits"]);
    expect(names(s.rest)).toEqual(["new"]);
  });

  test("show a project once: a pinned live one stays pinned", () => {
    const s = railSections(tiles, ["E:\\live-old"], new Set());
    expect(names(s.pinned)).toEqual(["live-old"]);
    expect(names(s.live)).toEqual([]);
    expect(names(s.rest)).toEqual(["new", "pinned", "mid", "waits"]);
  });

  test("skip a pin whose project is not shown", () => {
    expect(names(railSections(tiles, ["E:\\gone", "E:\\mid"], new Set()).pinned)).toEqual(["mid"]);
  });
});

describe("the rail's places while held", () => {
  const before = railSections([tile("a", 30), tile("b", 20), tile("c", 10)], [], new Set());

  test("stay put when a project goes live, and new projects join the end of their section", () => {
    const now = railSections([tile("a", 30), tile("b", 20), tile("c", 10, 1), tile("d", 40)], [], new Set());
    expect(names(now.live)).toEqual(["c"]);
    const kept = keepPlaces(now, before);
    expect(names(kept.live)).toEqual([]);
    expect(names(kept.rest)).toEqual(["a", "b", "c", "d"]);
    // The tiles shown are the newest: c's live mark shows where it was.
    expect(kept.rest[2]!.live).toBe(1);
  });

  test("drop a project that went away", () => {
    const now = railSections([tile("a", 30), tile("c", 10)], [], new Set());
    expect(names(keepPlaces(now, before).rest)).toEqual(["a", "c"]);
  });

  test("are the sections as they are when nothing holds them", () => {
    const now = railSections([tile("c", 10, 1)], [], new Set());
    expect(keepPlaces(now, null)).toBe(now);
  });
});
