// Phase 7b.21 item 197: groups in the chat's rail. The Hive view's regions show as groups, and the
// user makes groups of their own; a project shows in one group at most, a pinned one in Pinned. A
// group folds, pins among the pinned projects, and takes a project by its menu or a drag onto its
// heading; dropped on a region's group, the project's tile moves there.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { railGroups } from "./chat/railRules";
import { createFake, type Fake } from "./fake";
import type { RailGroup, Region, Tile } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const tile = (key: string, q: number, lastActiveMs: number, parent: string | null = null): Tile =>
  ({ key, name: key, alias: null, parent, path: key, cell: { q, r: 0 }, hue: 0, lastActiveMs, sessions: [], live: 0, busy: 0, unsaved: 0 }) as unknown as Tile;

describe("item 197: which group a project shows in", () => {
  const tiles = [tile("a", 0, 5), tile("b", 1, 4), tile("c", 2, 3), tile("d", 9, 2), tile("e", 3, 1), tile("a-sub", 0, 6, "a")];
  const regions: Region[] = [{ id: "r1", name: "Floor", tint: 0, cells: [0, 1, 2].map((q) => ({ q, r: 0 })) }, { id: "r2", name: "Empty", tint: 1, cells: [{ q: 50, r: 0 }] }];
  const groups: RailGroup[] = [{ id: "g1", name: "Week", members: ["b", "e"] }, { id: "g2", name: "Later", members: [] }];

  test("the user's group first, else the region its tile sits on; a pinned project in Pinned", () => {
    const { blocks, grouped } = railGroups(tiles, groups, regions, ["c"], ["g1"]);
    expect(blocks.map((b) => [b.id, b.tiles.map((t) => t.key), b.folded, b.region])).toEqual([
      ["g1", ["b", "e"], true, false],
      ["g2", [], false, false],
      ["r1", ["a"], false, true],
    ]);
    // A region with nothing to show is left out; a group the user made shows, empty, to drop into.
    expect(blocks.some((b) => b.id === "r2")).toBe(false);
    expect([...grouped].sort()).toEqual(["a", "b", "e"]);
  });

  test("a sub-project follows its project, and is never grouped on its own", () => {
    const { grouped } = railGroups(tiles, [{ id: "g1", name: "Week", members: ["a-sub"] }], [], [], []);
    expect(grouped.has("a-sub")).toBe(false);
  });
});

describe("item 197: the rail's groups", () => {
  const initial = useHive.getState();
  let fake: Fake;

  beforeEach(() => {
    useHive.setState(initial, true);
    fake = createFake({ now: Date.now(), projects: 6 } as never);
    setIpc(fake);
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  async function rail(groups: RailGroup[] = []) {
    fake.state.groups = groups;
    render(<App />);
    const nav = await screen.findByRole("navigation", { name: "Projects" });
    fireEvent.click(within(nav).getByRole("button", { name: "Show project names" }));
    await within(nav).findByRole("searchbox", { name: "Filter projects" });
    return nav;
  }

  const keyOf = (name: string) => fake.state.tiles.find((t) => t.name === name)!.key;
  const row = (nav: HTMLElement, name: string) => within(nav).getByRole("button", { name: new RegExp(`^${name}(,|$| \\()`) });

  test("a group shows its projects under its heading, not in Recent, and its heading folds it", async () => {
    const nav = await rail([{ id: "g1", name: "This week", members: [keyOf("delta-api")] }]);
    const group = within(nav).getByRole("group", { name: "This week" });
    expect(within(group).getByRole("button", { name: /^delta-api/ })).toBeDefined();
    expect(within(within(nav).getByRole("group", { name: "Recent" })).queryByRole("button", { name: /^delta-api/ })).toBeNull();
    fireEvent.click(within(group).getByRole("button", { name: "This week, 1 project" }));
    await waitFor(() => expect(fake.calls).toContain("foldGroup g1 true"));
    await waitFor(() => expect(within(within(nav).getByRole("group", { name: "This week" })).queryByRole("button", { name: /^delta-api/ })).toBeNull());
  });

  test("a project's menu moves it into a group, takes it out, or makes a new group for it", async () => {
    const nav = await rail([{ id: "g1", name: "This week", members: [] }]);
    fireEvent.contextMenu(row(nav, "ember"));
    fireEvent.click(screen.getByRole("menuitem", { name: "Move to This week" }));
    await waitFor(() => expect(fake.calls).toContain(`setGroup ${keyOf("ember")} g1`));
    fireEvent.contextMenu(row(nav, "ember"));
    fireEvent.click(screen.getByRole("menuitem", { name: "Take out of This week" }));
    await waitFor(() => expect(fake.calls).toContain(`setGroup ${keyOf("ember")} null`));
    fireEvent.contextMenu(row(nav, "ember"));
    const form = screen.getByRole("form", { name: "New group" });
    fireEvent.change(within(form).getByRole("textbox", { name: "Group name" }), { target: { value: "Games" } });
    fireEvent.submit(form);
    await waitFor(() => expect(fake.calls).toContain(`setGroup ${keyOf("ember")} g2`));
    expect(within(within(nav).getByRole("group", { name: "Games" })).getByRole("button", { name: /^ember/ })).toBeDefined();
  });

  test("a group's heading menu renames, pins and deletes it; pinned, it shows in Pinned", async () => {
    const nav = await rail([{ id: "g1", name: "This week", members: [keyOf("ember")] }]);
    const head = () => within(nav).getByRole("button", { name: /^(This week|Soon), 1 project/ });
    fireEvent.contextMenu(head());
    fireEvent.click(screen.getByRole("menuitem", { name: "Pin to the top of the rail" }));
    await waitFor(() => expect(fake.calls).toContain("setPinned g1 true"));
    await waitFor(() => expect(within(within(nav).getByRole("group", { name: "Pinned" })).getByRole("button", { name: "This week, 1 project" })).toBeDefined());
    fireEvent.contextMenu(head());
    const form = screen.getByRole("form", { name: "Rename the group" });
    fireEvent.change(within(form).getByRole("textbox", { name: "Group name" }), { target: { value: "Soon" } });
    fireEvent.submit(form);
    await waitFor(() => expect(fake.calls).toContain('renameGroup g1 "Soon"'));
    fireEvent.contextMenu(head());
    fireEvent.click(screen.getByRole("menuitem", { name: "Delete the group" }));
    await waitFor(() => expect(fake.calls).toContain("deleteGroup g1"));
    await waitFor(() => expect(within(nav).queryByRole("group", { name: "Soon" })).toBeNull());
  });

  test("a project dragged onto a group's heading goes into it", async () => {
    const nav = await rail([{ id: "g1", name: "This week", members: [] }]);
    const head = within(nav).getByRole("button", { name: "This week, 0 projects" });
    vi.spyOn(head, "getBoundingClientRect").mockReturnValue({ top: 100, bottom: 120, left: 0, right: 200, width: 200, height: 20, x: 0, y: 100, toJSON: () => ({}) });
    const ember = row(nav, "ember");
    fireEvent.pointerDown(ember, { button: 0, pointerId: 3, clientY: 300 });
    fireEvent.pointerMove(ember, { pointerId: 3, clientY: 110 });
    expect(head.className).toContain("drop-into");
    fireEvent.pointerUp(ember, { pointerId: 3, clientY: 110 });
    await waitFor(() => expect(fake.calls).toContain(`setGroup ${keyOf("ember")} g1`));
  });
});
