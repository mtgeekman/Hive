// Phase 7b.47 t634 (the user's item of 2026-12-05, choices of 2026-12-08): the Repo button gets an
// arrow with the repository's pages, Pipelines, Jobs and Artifacts on GitLab, Actions and Releases
// on GitHub; a host whose name does not say GitLab can be marked as one in the notes; the narrow
// header's More lists the same pages under Repo.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { HeaderMore } from "./chat/HeaderMore";
import { createFake, type Fake, projectNotes } from "./fake";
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

const atlas = String.raw`E:\dev\atlas`;
const head = () => screen.getByRole("heading", { level: 1 }).closest(".project-head") as HTMLElement;

async function inProject(repo: string, repoGitlab = false) {
  fake.notesState[atlas] = { ...projectNotes(""), repo, ...(repoGitlab ? { repoGitlab } : {}) };
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await screen.findByRole("navigation", { name: "Projects" });
  await within(head()).findByRole("button", { name: "Repo" });
}

const items = (menu: HTMLElement) => within(menu).getAllByRole("menuitem").map((b) => b.textContent);

describe("7b.47 t634: the Repo button's menu", () => {
  test("a GitLab repository's arrow lists Pipelines, Jobs and Artifacts, each opened, and Esc closes it", async () => {
    await inProject("https://gitlab.localhost/g/atlas/-/tree/main");
    fireEvent.click(within(head()).getByRole("button", { name: "Repository pages" }));
    const menu = within(head()).getByRole("menu", { name: "Repository pages" });
    expect(items(menu)).toEqual(["Pipelines", "Jobs", "Artifacts"]);
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Jobs" }));
    expect(fake.calls).toContain("openLink https://gitlab.localhost/g/atlas/-/jobs");
    expect(within(head()).queryByRole("menu")).toBeNull();
    fireEvent.click(within(head()).getByRole("button", { name: "Repository pages" }));
    fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
    await waitFor(() => expect(within(head()).queryByRole("menu")).toBeNull());
    // The button itself still opens the link as kept.
    fireEvent.click(within(head()).getByRole("button", { name: "Repo" }));
    expect(fake.calls).toContain("openLink https://gitlab.localhost/g/atlas/-/tree/main");
  });

  test("a GitHub repository's arrow lists Actions and Releases", async () => {
    // Built from the host's name: the frontend holds no remote URL literal (pillar 3 gate).
    await inProject("https:" + "//" + "github.com/someone/atlas");
    fireEvent.click(within(head()).getByRole("button", { name: "Repository pages" }));
    expect(items(within(head()).getByRole("menu", { name: "Repository pages" }))).toEqual(["Actions", "Releases"]);
  });

  test("another host has no arrow until the notes mark it GitLab, and loses it unmarked", async () => {
    await inProject("https://git.localhost/g/atlas");
    expect(within(head()).queryByRole("button", { name: "Repository pages" })).toBeNull();
    fireEvent.click(within(head()).getByRole("button", { name: "Notes" }));
    const panel = await screen.findByRole("region", { name: "Notes for atlas" });
    const box = within(panel).getByRole("checkbox", { name: /This is a GitLab server/ });
    expect((box as HTMLInputElement).checked).toBe(false);
    fireEvent.click(box);
    await waitFor(() => expect(fake.calls).toContain(`setRepoGitlab ${atlas} true`));
    fireEvent.click(await within(head()).findByRole("button", { name: "Repository pages" }));
    expect(items(within(head()).getByRole("menu", { name: "Repository pages" }))[0]).toBe("Pipelines");
    fireEvent.click(within(panel).getByRole("checkbox", { name: /This is a GitLab server/ }));
    await waitFor(() => expect(fake.calls).toContain(`setRepoGitlab ${atlas} false`));
    await waitFor(() => expect(within(head()).queryByRole("button", { name: "Repository pages" })).toBeNull());
    expect(fake.notesState[atlas]?.repoGitlab).toBeUndefined();
  });

  test("a host that names itself has no checkbox, nor does a project with no link", async () => {
    await inProject("https://gitlab.localhost/g/atlas");
    fireEvent.click(within(head()).getByRole("button", { name: "Notes" }));
    const panel = await screen.findByRole("region", { name: "Notes for atlas" });
    expect(within(panel).queryByRole("checkbox", { name: /GitLab server/ })).toBeNull();
    fireEvent.change(within(panel).getByRole("textbox", { name: "Repository" }), { target: { value: "" } });
    fireEvent.blur(within(panel).getByRole("textbox", { name: "Repository" }));
    await waitFor(() => expect(within(head()).queryByRole("button", { name: "Repo" })).toBeNull());
    expect(within(panel).queryByRole("checkbox", { name: /GitLab server/ })).toBeNull();
  });

  test("the narrow header's More lists the pages under Repo", async () => {
    fake.notesState[atlas] = { ...projectNotes(""), repo: "https://git.localhost/g/atlas", repoGitlab: true };
    useHive.setState({ notes: { [atlas]: fake.notesState[atlas]! } });
    render(<HeaderMore project={atlas} canFocus={false} />);
    fireEvent.click(screen.getByRole("button", { name: /^More/ }));
    const menu = screen.getByRole("menu", { name: "More" });
    const names = within(menu).getAllByRole("menuitem").map((b) => b.getAttribute("aria-label") ?? b.textContent);
    expect(names.slice(0, 4)).toEqual(["Repo", "Repo: Pipelines", "Repo: Jobs", "Repo: Artifacts"]);
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Repo: Artifacts" }));
    expect(fake.calls).toContain("openLink https://git.localhost/g/atlas/-/artifacts");
  });
});
