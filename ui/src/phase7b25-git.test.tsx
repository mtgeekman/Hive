// Phase 7b.25, item 255 (decided with the user 2026-11-11; mock-up of the same date): the git pane
// beside a project's terminal, on the fake's repository (main, 2 ahead and 1 behind origin, one
// file staged, two not). Core's half is `crates/hive-core/tests/phase7b25_git.rs`.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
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

const dock = () => screen.getByRole("region", { name: "Terminal" });
const pane = () => screen.getByRole("complementary", { name: "Git" });
const acts = () => fake.calls.filter((c) => c.startsWith("gitAct"));

/** cinder's chat with the git pane open beside it (since 7b.28, item 265), and read. */
async function opened() {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
  fireEvent.click(screen.getByRole("button", { name: "Git" }));
  await within(pane()).findByRole("button", { name: "main" });
}

describe("the git pane beside the terminal", () => {
  test("shows the branch, what to pull and push, and the staged and changed files", async () => {
    await opened();
    const p = pane();
    expect(within(p).getByRole("button", { name: /Pull 1/ })).toBeTruthy();
    expect(within(p).getByRole("button", { name: /Push 2/ })).toBeTruthy();
    expect(within(p).getByText(/fetched 4 min ago/)).toBeTruthy();
    const staged = within(p).getByRole("region", { name: "Staged" });
    expect(within(staged).getByRole("button", { name: "Unstage owner.rs" })).toBeTruthy();
    const changed = within(p).getByRole("region", { name: "Changes" });
    expect(within(changed).getByRole("button", { name: "Stage LiveRows.tsx" })).toBeTruthy();
    expect(within(changed).getByText("new")).toBeTruthy();
    // The dock is the terminal's alone, and stays as it was (since 7b.28, item 265).
    expect(useHive.getState().dockOpen).toBe(false);
    expect(within(dock()).queryByRole("complementary", { name: "Git" })).toBeNull();
  });

  test("Stage moves a file to Staged, and Commit takes only what is staged, once it has a message", async () => {
    await opened();
    fireEvent.click(within(pane()).getByRole("button", { name: "Stage LiveRows.tsx" }));
    await waitFor(() => expect(acts()).toEqual(["gitAct stage ui/src/chat/LiveRows.tsx"]));
    await within(within(pane()).getByRole("region", { name: "Staged" })).findByRole("button", { name: "Unstage LiveRows.tsx" });
    const commit = within(pane()).getByRole("button", { name: "Commit" });
    expect((commit as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(within(pane()).getByRole("textbox", { name: "Commit message" }), { target: { value: "chat: the waiting bubble" } });
    expect((commit as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(commit);
    await waitFor(() => expect(acts()).toContain("gitAct commit chat: the waiting bubble"));
    await waitFor(() => expect((within(pane()).getByRole("textbox", { name: "Commit message" }) as HTMLTextAreaElement).value).toBe(""));
    expect(within(pane()).queryByRole("region", { name: "Staged" })).toBeNull();
    expect(within(pane()).getByRole("button", { name: /Push 3/ })).toBeTruthy();
  });

  test("Fetch, Pull and Push run only on a click, and say what git said", async () => {
    await opened();
    expect(acts()).toEqual([]);
    fireEvent.click(within(pane()).getByRole("button", { name: "Fetch from origin" }));
    await waitFor(() => expect(acts()).toEqual(["gitAct fetch"]));
    fireEvent.click(within(pane()).getByRole("button", { name: /Pull 1/ }));
    await waitFor(() => expect(acts()).toContain("gitAct pull"));
    expect(await within(pane()).findByText("Fast-forward")).toBeTruthy();
    fireEvent.click(within(pane()).getByRole("button", { name: /Push 2/ }));
    await waitFor(() => expect(acts()).toContain("gitAct push"));
    await within(pane()).findByRole("button", { name: /^↑ Push$/ });
  });

  test("a branch with no upstream offers to publish it", async () => {
    fake.git.status!.upstream = null;
    await opened();
    expect(within(pane()).getByRole("button", { name: /Publish branch/ })).toBeTruthy();
    expect((within(pane()).getByRole("button", { name: /Pull/ }) as HTMLButtonElement).disabled).toBe(true);
  });

  test("what git refuses shows as git said it, and changes nothing", async () => {
    await opened();
    fake.git.fail = "fatal: Not possible to fast-forward, aborting.";
    fireEvent.click(within(pane()).getByRole("button", { name: /Pull 1/ }));
    expect((await within(pane()).findByRole("alert")).textContent).toContain("Not possible to fast-forward");
  });

  // Since 7b.28 (item 265): Close takes it out of the room and the header's Git button brings it
  // back; it folded to a strip beside the terminal before.
  test("Close takes it out of the room, and the header's Git button brings it back", async () => {
    await opened();
    expect(screen.getByRole("button", { name: "Git" }).getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(within(pane()).getByRole("button", { name: "Close git" }));
    expect(screen.queryByRole("complementary", { name: "Git" })).toBeNull();
    expect(screen.getByRole("button", { name: "Git" }).getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(screen.getByRole("button", { name: "Git" }));
    await within(pane()).findByRole("button", { name: "main" });
  });

  test("a file opens its diff, which can stage it", async () => {
    await opened();
    fireEvent.click(within(pane()).getByRole("button", { name: "ui/src/chat/LiveRows.tsx: see its diff" }));
    expect(await within(pane()).findByText("new ui/src/chat/LiveRows.tsx")).toBeTruthy();
    expect(fake.calls).toContain("gitDiff ui/src/chat/LiveRows.tsx false false");
    fireEvent.click(within(pane()).getByRole("button", { name: "Stage file" }));
    await waitFor(() => expect(acts()).toEqual(["gitAct stage ui/src/chat/LiveRows.tsx"]));
    await within(pane()).findByRole("region", { name: "Staged" });
  });

  test("History lists the commits and opens one with its files", async () => {
    await opened();
    fireEvent.click(within(pane()).getByRole("tab", { name: "History" }));
    const commits = await within(pane()).findByRole("list", { name: "Commits" });
    expect(within(commits).getAllByRole("button").map((b) => b.textContent)).toEqual(["57942b5fix: rustfmt the tested list", "70ca688release: version 0.10.2"]);
    expect(await within(pane()).findByText("The body.")).toBeTruthy();
    fireEvent.click(within(pane()).getByRole("button", { name: "crates/hive-core/src/overview.rs: see its diff" }));
    await waitFor(() => expect(fake.calls).toContain("gitCommitDiff 57942b5aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa crates/hive-core/src/overview.rs"));
  });

  test("the branch menu switches to a branch and makes one", async () => {
    await opened();
    fireEvent.click(within(pane()).getByRole("button", { name: "main" }));
    const menu = await within(pane()).findByRole("menu", { name: "Branches" });
    fireEvent.click(await within(menu).findByRole("menuitemradio", { name: "feature/git-pane" }));
    await waitFor(() => expect(acts()).toEqual(["gitAct switch feature/git-pane"]));
    await within(pane()).findByRole("button", { name: "feature/git-pane" });
    fireEvent.click(within(pane()).getByRole("button", { name: "feature/git-pane" }));
    const again = await within(pane()).findByRole("menu", { name: "Branches" });
    fireEvent.change(within(again).getByRole("textbox", { name: "New branch name" }), { target: { value: "fix/x" } });
    fireEvent.click(within(again).getByRole("button", { name: "Make" }));
    await waitFor(() => expect(acts()).toContain("gitAct createBranch fix/x"));
  });

  test("a folder in no repository says so", async () => {
    fake.git.status = null;
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    fireEvent.click(screen.getByRole("button", { name: "Git" }));
    expect(await within(pane()).findByText("This project's folder is not in a git repository.")).toBeTruthy();
  });

  test("the window gaining the focus reads the repository again", async () => {
    await opened();
    const reads = () => fake.calls.filter((c) => c.startsWith("gitStatus")).length;
    const before = reads();
    act(() => {
      window.dispatchEvent(new Event("focus"));
    });
    await waitFor(() => expect(reads()).toBeGreaterThan(before));
  });
});

describe("the Tags tab", () => {
  test("lists the tags, each with its own Push, and Push in the header sends none", async () => {
    await opened();
    fireEvent.click(within(pane()).getByRole("tab", { name: "Tags" }));
    const list = await within(pane()).findByRole("list", { name: "Tags" });
    expect(within(list).getAllByRole("listitem").map((li) => li.querySelector(".git-tag-name")?.textContent)).toEqual(["v0.10.2", "v0.10.1"]);
    fireEvent.click(within(list).getByRole("button", { name: "Push tag v0.10.1" }));
    await waitFor(() => expect(acts()).toEqual(["gitAct pushTag v0.10.1"]));
    expect(await within(pane()).findByText(/new tag/)).toBeTruthy();
  });

  test("tags the commit checked out, annotated with a message or lightweight", async () => {
    await opened();
    fireEvent.click(within(pane()).getByRole("tab", { name: "Tags" }));
    const form = await within(pane()).findByRole("form", { name: "New tag" });
    const tag = within(form).getByRole("button", { name: "Tag 57942b5" });
    fireEvent.change(within(form).getByRole("textbox", { name: "Tag name" }), { target: { value: "v0.11.0" } });
    // Annotated by default: no message, no tag.
    expect((tag as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(within(form).getByRole("textbox", { name: "Tag message" }), { target: { value: "Hive 0.11.0" } });
    fireEvent.click(tag);
    await waitFor(() => expect(fake.git.tags[0]).toMatchObject({ name: "v0.11.0", annotated: true, subject: "Hive 0.11.0" }));
    await within(within(pane()).getByRole("list", { name: "Tags" })).findByText("v0.11.0");
    // Lightweight: a name is enough.
    fireEvent.click(within(form).getByRole("checkbox", { name: "Annotated" }));
    expect(within(form).queryByRole("textbox", { name: "Tag message" })).toBeNull();
    fireEvent.change(within(form).getByRole("textbox", { name: "Tag name" }), { target: { value: "checkpoint" } });
    fireEvent.click(within(form).getByRole("button", { name: "Tag 57942b5" }));
    await waitFor(() => expect(fake.git.tags.find((t) => t.name === "checkpoint")?.annotated).toBe(false));
  });

  test("a tag git refuses says why", async () => {
    await opened();
    fireEvent.click(within(pane()).getByRole("tab", { name: "Tags" }));
    const form = await within(pane()).findByRole("form", { name: "New tag" });
    fireEvent.click(within(form).getByRole("checkbox", { name: "Annotated" }));
    fireEvent.change(within(form).getByRole("textbox", { name: "Tag name" }), { target: { value: "v0.10.2" } });
    fireEvent.click(within(form).getByRole("button", { name: "Tag 57942b5" }));
    expect((await within(pane()).findByRole("alert")).textContent).toContain("already exists");
  });
});

describe("the folded dock (the user's ask, 2026-11-11)", () => {
  async function folded() {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    expect(useHive.getState().dockOpen).toBe(false);
  }

  test("a click anywhere on its bar opens it, the terminal's alone since 7b.28", async () => {
    await folded();
    fireEvent.click(dock().querySelector(".terminal-where")!);
    expect(useHive.getState().dockOpen).toBe(true);
    expect(within(dock()).getByRole("button", { name: "Start terminal" })).toBeTruthy();
    expect(within(dock()).queryByRole("complementary", { name: "Git" })).toBeNull();
  });

  test("says the git pane is there, and its word opens the pane beside the chat", async () => {
    await folded();
    const open = await within(dock()).findByRole("button", { name: "Open git: main ↑2 ↓1, 3 changes" });
    expect(open.textContent).toBe("Gitmain ↑2 ↓13 changes");
    fireEvent.click(open);
    expect(useHive.getState().dockOpen).toBe(false);
    await within(pane()).findByRole("button", { name: "main" });
    expect(within(dock()).queryByRole("complementary", { name: "Git" })).toBeNull();
  });

  test("a folder in no repository has no git word", async () => {
    fake.git.status = null;
    await folded();
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith("gitStatus"))).toBe(true));
    expect(within(dock()).queryByRole("button", { name: /Open git/ })).toBeNull();
  });
});

describe("the 7b.25 review's UI findings", () => {
  test("finding 7: History reads the log again after an act, such as a branch switch", async () => {
    await opened();
    fireEvent.click(within(pane()).getByRole("tab", { name: "History" }));
    await within(pane()).findByRole("list", { name: "Commits" });
    const logs = () => fake.calls.filter((c) => c.startsWith("gitLog")).length;
    const before = logs();
    fireEvent.click(within(pane()).getByRole("button", { name: "main" }));
    const menu = await within(pane()).findByRole("menu", { name: "Branches" });
    fireEvent.click(await within(menu).findByRole("menuitemradio", { name: "feature/git-pane" }));
    await waitFor(() => expect(logs()).toBeGreaterThan(before));
    // And on the refresh button.
    const after = logs();
    fireEvent.click(within(pane()).getByRole("button", { name: "Read the repository again" }));
    await waitFor(() => expect(logs()).toBeGreaterThan(after));
  });
});

describe("the 7b.25 re-review's UI findings", () => {
  test("RR5: a failed log read's alert goes once a later read succeeds", async () => {
    await opened();
    const real = fake.gitLog.bind(fake);
    let fail = true;
    fake.gitLog = async (root) => {
      if (fail) throw "fatal: unable to read the log";
      return real(root);
    };
    fireEvent.click(within(pane()).getByRole("tab", { name: "History" }));
    expect((await within(pane()).findByRole("alert")).textContent).toContain("unable to read the log");
    fail = false;
    fireEvent.click(within(pane()).getByRole("button", { name: "Read the repository again" }));
    await within(pane()).findByRole("list", { name: "Commits" });
    expect(within(pane()).queryByRole("alert")).toBeNull();
  });
});
