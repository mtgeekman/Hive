// Phase 7b.50 (pillar 1 amendment 2026-12-22): the git pane's worktrees, on the fake's repository
// (the project's `main`, `side` with one change, a clean detached one with ignored files and a
// session in it, and one whose folder is gone). Core's half is `tests/phase7b50_worktrees.rs`.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
const SIDE = "E:/dev/cinder-side";
const DONE = "E:/dev/cinder/.trees/done";
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

const pane = () => within(screen.getByRole("complementary", { name: "Git" }));
const acts = () => fake.calls.filter((c) => c.startsWith("gitAct"));
const menu = () => pane().findByRole("group", { name: "Worktrees" });

async function opened() {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
  fireEvent.click(screen.getByRole("button", { name: "Git" }));
  await pane().findByRole("button", { name: "main" });
}

/** Waits on the pane of the moment: another worktree's is a new one. */
const backAtMain = () => waitFor(() => expect(pane().getByRole("button", { name: "main" })).toBeTruthy());

async function list() {
  fireEvent.click(pane().getByRole("button", { name: "Worktrees" }));
  const m = within(await menu());
  await m.findByText(SIDE);
  return m;
}

async function show(path: string) {
  const m = await list();
  fireEvent.click(m.getByText(path));
  await waitFor(() => expect(pane().getByText(/Showing the worktree at/)).toBeTruthy());
}

test("the menu lists each worktree with its branch and state, and offers Remove only where it may be", async () => {
  await opened();
  const m = await list();
  const row = (path: string) => m.getByText(path).closest("button") as HTMLButtonElement;
  expect(row("E:/dev/cinder").textContent).toContain("main · this project3 changed");
  expect(row("E:/dev/cinder").disabled).toBe(true);
  expect(row(SIDE).textContent).toContain("1 changed");
  expect(row(DONE).textContent).toContain("detached at 70ca688clean");
  expect(row("C:/tmp/gone").textContent).toContain("folder gone");
  expect(row("C:/tmp/gone").disabled).toBe(true);
  expect(m.getAllByRole("button", { name: /^Remove the worktree/ })).toHaveLength(2);
  expect(acts()).toEqual([]);
});

test("a worktree picked shows its changes, history and diffs, and commits there", async () => {
  await opened();
  await show(SIDE);
  await pane().findByRole("button", { name: "Stage side.rs" });
  // What the amendment leaves out: branches, sync and tags.
  for (const name of ["side", "Fetch from origin", /Pull/, /Push|Publish/]) expect(pane().queryByRole("button", { name })).toBeNull();
  expect(pane().queryByRole("tab", { name: "Tags" })).toBeNull();
  fireEvent.click(pane().getByRole("button", { name: "src/side.rs: see its diff" }));
  await waitFor(() => expect(fake.calls).toContain(`gitDiff src/side.rs false false in ${SIDE}`));
  fireEvent.click(pane().getByRole("button", { name: "Stage file" }));
  await waitFor(() => expect(acts()).toEqual([`gitAct stage src/side.rs in ${SIDE}`]));
  await pane().findByRole("button", { name: "Unstage side.rs" });
  fireEvent.change(pane().getByRole("textbox", { name: "Commit message" }), { target: { value: "there" } });
  fireEvent.click(pane().getByRole("button", { name: "Commit" }));
  await waitFor(() => expect(acts()).toContain(`gitAct commit there in ${SIDE}`));
  fireEvent.click(pane().getByRole("tab", { name: "History" }));
  await pane().findByText("side work");
  await waitFor(() => expect(fake.calls.some((c) => c.startsWith("gitCommitDetail") && c.endsWith(` in ${SIDE}`))).toBe(true));
  // The project's own repository was not touched, and Back shows it again.
  expect(fake.git.log[0]!.subject).toBe("fix: rustfmt the tested list");
  fireEvent.click(pane().getByRole("button", { name: "Back to the project" }));
  await backAtMain();
  expect(pane().queryByText(/Showing the worktree at/)).toBeNull();
});

test("a commit message belongs to the worktree it was typed in", async () => {
  await opened();
  const box = () => pane().getByRole("textbox", { name: "Commit message" }) as HTMLTextAreaElement;
  fireEvent.change(box(), { target: { value: "for main" } });
  await show(SIDE);
  await waitFor(() => expect(box().value).toBe(""));
  fireEvent.click(pane().getByRole("button", { name: "Back to the project" }));
  await waitFor(() => expect(box().value).toBe("for main"));
});

test("Commit… from the header's Git menu goes back to the project's own folder", async () => {
  await opened();
  await show(SIDE);
  useHive.getState().askGitCommit();
  await backAtMain();
  await waitFor(() => expect(document.activeElement).toBe(pane().getByRole("textbox", { name: "Commit message" })));
});

test("Remove asks first, naming the ignored files and the session there, and keeps it by default", async () => {
  await opened();
  let m = await list();
  fireEvent.click(m.getByRole("button", { name: /^Remove the worktree detached/ }));
  const ask = within(await pane().findByRole("alertdialog", { name: "Remove a worktree" }));
  const files = await ask.findByRole("list", { name: "Ignored files deleted with it" });
  expect(files.textContent).toBe(".envtarget/");
  expect(ask.getByText("1 session is running in this folder.")).toBeTruthy();
  expect(document.activeElement).toBe(ask.getByRole("button", { name: "Keep it" }));
  // Esc goes back to the list, and again closes it; the chat stays.
  fireEvent.keyDown(window, { key: "Escape" });
  m = within(await menu());
  expect(acts()).toEqual([]);
  fireEvent.click(await m.findByRole("button", { name: /^Remove the worktree detached/ }));
  const again = within(await pane().findByRole("alertdialog", { name: "Remove a worktree" }));
  const remove = again.getByRole("button", { name: "Remove" }) as HTMLButtonElement;
  await waitFor(() => expect(remove.disabled).toBe(false));
  fireEvent.click(remove);
  await waitFor(() => expect(acts()).toEqual([`gitAct removeWorktree ${DONE} .env,target/`]));
  await pane().findByText(`Removed the worktree at ${DONE}.`);
  expect(useHive.getState().view.kind).toBe("session");
});

test("one with changes says why it stays, with no Remove", async () => {
  await opened();
  const m = await list();
  fireEvent.click(m.getByRole("button", { name: "Remove the worktree side" }));
  const ask = within(await pane().findByRole("alertdialog", { name: "Remove a worktree" }));
  await ask.findByText(/uncommitted changes/);
  expect(ask.queryByRole("button", { name: "Remove" })).toBeNull();
  expect(ask.getByRole("button", { name: "Back" })).toBeTruthy();
});

test("removing the one shown goes back to the project and says what git did", async () => {
  await opened();
  await show(DONE);
  const m = await list();
  fireEvent.click(m.getByRole("button", { name: /^Remove the worktree detached/ }));
  const remove = (await pane().findByRole("button", { name: "Remove" })) as HTMLButtonElement;
  await waitFor(() => expect(remove.disabled).toBe(false));
  fireEvent.click(remove);
  await backAtMain();
  expect(pane().getByText(`Removed the worktree at ${DONE}.`)).toBeTruthy();
  expect(acts()).toEqual([`gitAct removeWorktree ${DONE} .env,target/`]);
});

test("the entries whose folder is gone are cleared on a click", async () => {
  await opened();
  const m = await list();
  fireEvent.click(m.getByRole("button", { name: "Clear 1 whose folder is gone" }));
  await waitFor(() => expect(acts()).toEqual(["gitAct pruneWorktrees"]));
  const after = await list();
  expect(after.queryByText("C:/tmp/gone")).toBeNull();
  expect(after.queryByRole("button", { name: /^Clear/ })).toBeNull();
});

test("the branch menu closes the branches open in another worktree", async () => {
  await opened();
  fireEvent.click(pane().getByRole("button", { name: "main" }));
  const side = (await pane().findByRole("menuitemradio", { name: /^side/ })) as HTMLButtonElement;
  expect(side.disabled).toBe(true);
  expect(side.textContent).toContain("open in another worktree");
  expect((pane().getByRole("menuitemradio", { name: "feature/git-pane" }) as HTMLButtonElement).disabled).toBe(false);
});
