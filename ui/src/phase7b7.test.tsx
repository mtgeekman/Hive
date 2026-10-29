// Phase 7b.7's items (decided 2026-10-28 and 2026-10-29): each describe names its item.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const NOW = Date.now();

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: NOW });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("item 43: a session's proposal to change the project's notes, on a card", () => {
  const key = (name: string) => `E:\\dev\\${name}`;
  const head = () => screen.getByRole("heading", { level: 1 }).closest(".project-head") as HTMLElement;

  async function atlas() {
    fake.notesState[key("atlas")] = { text: "# Old", link: "https://wiki.hive.localhost/atlas" };
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    const view = useHive.getState().view;
    return view.kind === "session" ? view.session : "";
  }

  test("the card shows the notes now beside the proposed, waits on the user, and Accept writes them", async () => {
    const session = await atlas();
    act(() => void fake.live.propose(session, key("atlas"), { kind: "notes", before: "# Old", after: "# New\n- probe done" }));
    const card = await screen.findByRole("region", { name: "Change the project's notes?" });
    expect(within(card).getByLabelText("Now").textContent).toBe("# Old");
    expect(within(card).getByLabelText("Proposed").textContent).toBe("# New\n- probe done");
    expect(screen.getAllByText("Needs you").length).toBeGreaterThan(0);
    fireEvent.click(within(card).getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(fake.calls).toContain(`answerProposal ${session} proposal-1 true`));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Change the project's notes?" })).toBeNull());
    expect(useHive.getState().notes?.[key("atlas")]).toEqual({
      text: "# New\n- probe done",
      link: "https://wiki.hive.localhost/atlas",
    });
  });

  test("Decline writes nothing, and Accept after the notes changed says nothing was written", async () => {
    const session = await atlas();
    act(() => void fake.live.propose(session, key("atlas"), { kind: "notes", before: "# Old", after: "# New" }));
    fireEvent.click(within(await screen.findByRole("region", { name: "Change the project's notes?" })).getByRole("button", { name: "Decline" }));
    await waitFor(() => expect(fake.calls).toContain(`answerProposal ${session} proposal-1 false`));
    expect(fake.notesState[key("atlas")]?.text).toBe("# Old");

    act(() => void fake.live.propose(session, key("atlas"), { kind: "notes", before: "# Old", after: "# New" }));
    const card = await screen.findByRole("region", { name: "Change the project's notes?" });
    // The user's own edit lands between the proposal and the Accept.
    fake.notesState[key("atlas")] = { text: "# Mine", link: null };
    fireEvent.click(within(card).getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(useHive.getState().error ?? "").toContain("nothing was written"));
    expect(fake.notesState[key("atlas")]?.text).toBe("# Mine");
  });

  test("a link proposal says when it removes the link", async () => {
    const session = await atlas();
    act(() => void fake.live.propose(session, key("atlas"), { kind: "link", before: "https://wiki.hive.localhost/atlas", after: null }));
    const card = await screen.findByRole("region", { name: "Remove the project's wiki link?" });
    expect(within(card).getByLabelText("Now").textContent).toBe("https://wiki.hive.localhost/atlas");
    expect(within(card).getByLabelText("Proposed").textContent).toBe("No link");
    fireEvent.click(within(card).getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(useHive.getState().notes?.[key("atlas")]).toEqual({ text: "# Old", link: null }));
  });

  test("an open notes panel shows an accepted change, unless typing waits to be saved", async () => {
    const session = await atlas();
    fireEvent.click(within(head()).getByRole("button", { name: "Notes" }));
    const panel = await screen.findByRole("region", { name: "Notes for atlas" });
    expect(within(panel).getByRole("heading", { name: "Old" })).toBeDefined();
    act(() => void fake.live.propose(session, key("atlas"), { kind: "notes", before: "# Old", after: "# Accepted" }));
    fireEvent.click(within(await screen.findByRole("region", { name: "Change the project's notes?" })).getByRole("button", { name: "Accept" }));
    expect(await within(panel).findByRole("heading", { name: "Accepted" })).toBeDefined();
    expect((within(panel).getByRole("textbox", { name: "Wiki page" }) as HTMLInputElement).value).toBe(
      "https://wiki.hive.localhost/atlas",
    );

    // Typing not yet saved is the user's newer word: an accepted change does not replace it.
    fireEvent.click(within(panel).getByRole("button", { name: "Edit" }));
    fireEvent.change(within(panel).getByRole("textbox", { name: "Notes" }), { target: { value: "# Typing" } });
    act(() => void fake.live.propose(session, key("atlas"), { kind: "link", before: "https://wiki.hive.localhost/atlas", after: "https://wiki.hive.localhost/new" }));
    fireEvent.click(within(await screen.findByRole("region", { name: "Change the project's wiki link?" })).getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(useHive.getState().notes?.[key("atlas")]?.link).toBe("https://wiki.hive.localhost/new"));
    expect((within(panel).getByRole("textbox", { name: "Notes" }) as HTMLTextAreaElement).value).toBe("# Typing");
    expect((within(panel).getByRole("textbox", { name: "Wiki page" }) as HTMLInputElement).value).toBe("https://wiki.hive.localhost/new");
  });
});
