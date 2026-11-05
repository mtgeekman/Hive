// Phase 7b.21 item 204: a git repository link in the notes panel, beside the wiki link. Kept when
// its field is left or Enter is pressed, refused when it is no web address, opened from a Repo
// button in the project's header; Suggest fills it from the folder's origin remote, read on the
// click only; a session may propose it on a card.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { ProposalRow } from "./chat/LiveRows";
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

const atlas = String.raw`E:\dev\atlas`;
const head = () => screen.getByRole("heading", { level: 1 }).closest(".project-head") as HTMLElement;
const repoSaves = () => fake.calls.filter((c) => c.startsWith("setRepo"));

async function openNotes() {
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await screen.findByRole("navigation", { name: "Projects" });
  fireEvent.click(within(head()).getByRole("button", { name: "Notes" }));
  return screen.findByRole("region", { name: "Notes for atlas" });
}

describe("item 204: the repository link", () => {
  test("is kept on Enter, refused when no web address, and opens from the Repo button", async () => {
    const panel = await openNotes();
    expect(within(head()).queryByRole("button", { name: "Repo" })).toBeNull();
    const field = within(panel).getByRole("textbox", { name: "Repository" });
    fireEvent.change(field, { target: { value: "git@gitlab.localhost:g/atlas.git" } });
    fireEvent.blur(field);
    expect(await within(panel).findByText("git@gitlab.localhost:g/atlas.git is not an http or https address")).toBeDefined();
    fireEvent.change(field, { target: { value: "https://gitlab.localhost/g/atlas" } });
    fireEvent.keyDown(field, { key: "Enter" });
    await waitFor(() => expect(repoSaves().at(-1)).toBe(`setRepo ${atlas} "https://gitlab.localhost/g/atlas"`));
    expect(within(panel).queryByText(/not an http or https address/)).toBeNull();
    fireEvent.click(await within(head()).findByRole("button", { name: "Repo" }));
    expect(fake.calls).toContain("openLink https://gitlab.localhost/g/atlas");
    // Left unchanged, nothing more is saved; the notes' own saves never carry it.
    const before = repoSaves().length;
    fireEvent.blur(field);
    expect(repoSaves().length).toBe(before);
    expect(fake.calls.filter((c) => c.startsWith("setNotes"))).toEqual([]);
  });

  test("Suggest fills it from the folder's origin remote and keeps it; with none it says so", async () => {
    fake.origins[atlas] = "https://gitlab.localhost/g/atlas";
    const panel = await openNotes();
    expect(fake.calls.filter((c) => c.startsWith("repoSuggestion"))).toEqual([]);
    fireEvent.click(within(panel).getByRole("button", { name: "Suggest" }));
    await waitFor(() => expect(repoSaves().at(-1)).toBe(`setRepo ${atlas} "https://gitlab.localhost/g/atlas"`));
    expect((within(panel).getByRole("textbox", { name: "Repository" }) as HTMLInputElement).value).toBe("https://gitlab.localhost/g/atlas");
    delete fake.origins[atlas];
    fireEvent.click(within(panel).getByRole("button", { name: "Suggest" }));
    expect(await within(panel).findByText("This folder's git repository names no origin Hive can open.")).toBeDefined();
    expect(repoSaves()).toHaveLength(1);
  });

  test("a session's proposal shows on a card of its own, the link it replaces beside it", () => {
    render(
      <ProposalRow
        session="s"
        card={{ requestId: "r1", project: atlas, change: { kind: "repo", before: null, after: "https://gitlab.localhost/g/atlas" }, summary: null, sinceMs: 0 }}
      />,
    );
    const card = screen.getByRole("region", { name: "Change the project's repository link?" });
    expect(within(card).getByText("No link")).toBeDefined();
    expect(within(card).getByText("https://gitlab.localhost/g/atlas")).toBeDefined();
  });

  test("a link kept elsewhere, as a session's accepted card, shows in the field", async () => {
    const panel = await openNotes();
    const field = within(panel).getByRole("textbox", { name: "Repository" }) as HTMLInputElement;
    const kept = useHive.getState().notes![atlas]!;
    useHive.setState({ notes: { ...useHive.getState().notes, [atlas]: { ...kept, repo: "https://gitlab.localhost/g/new" } } });
    await waitFor(() => expect(field.value).toBe("https://gitlab.localhost/g/new"));
  });
});
