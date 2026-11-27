// Phase 7b.40: chat sessions, and the git pane's History read deferred from 7b.37.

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

afterEach(cleanup);

// Deferred from 7b.37: a failed read of a commit's details took the History's alert, which hid
// the commit list, and the pane's refresh never read that commit's details again.
describe("the git pane's History", () => {
  test("a failed commit read keeps the list, and the refresh reads the commit again", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    act(() => useHive.getState().setGitOpen(true));
    const pane = await screen.findByRole("region", { name: "Git pane" });
    const real = fake.gitCommitDetail.bind(fake);
    fake.gitCommitDetail = async () => {
      fake.gitCommitDetail = real;
      throw "fatal: unable to read tree: the repository is locked";
    };
    fireEvent.click(within(pane).getByRole("tab", { name: /^History/ }));
    expect(await within(pane).findByText(/the repository is locked/)).toBeTruthy();
    expect(within(pane).getByRole("list", { name: "Commits" })).toBeTruthy();
    fireEvent.click(within(pane).getByRole("button", { name: "Read the repository again" }));
    expect(await within(pane).findByText("The body.")).toBeTruthy();
    expect(within(pane).queryByText(/the repository is locked/)).toBeNull();
  });
});
