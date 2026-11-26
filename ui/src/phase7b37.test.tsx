// Phase 7b.37: the user's bug reports of 2026-11-26.

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

// The git pane's refresh left the Tags tab's list as it was: a tag made outside Hive (a terminal,
// a fetch) showed only once the tab was opened again.
describe("the git pane's Tags tab", () => {
  test("reads its list again on the pane's refresh", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    act(() => useHive.getState().setGitOpen(true));
    const pane = await screen.findByRole("region", { name: "Git pane" });
    fireEvent.click(within(pane).getByRole("tab", { name: /^Tags/ }));
    const list = await within(pane).findByRole("list", { name: "Tags" });
    expect(within(list).queryByText("v9.9.9")).toBeNull();
    fake.git.tags.unshift({ name: "v9.9.9", commit: "57942b5", annotated: false, subject: "made in a terminal", timeMs: Date.now() });
    fireEvent.click(within(pane).getByRole("button", { name: "Read the repository again" }));
    expect(await within(pane).findByText("v9.9.9")).toBeTruthy();
  });
});
