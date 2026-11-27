// Phase 7b.21 item 200: the CLAUDE.md editor and the skills editor show the unsaved text against
// the file as Hive last read or saved it, side by side with the editor: Formatted and Raw, the
// changed words marked, kept up to date a moment after typing stops.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { DIFF_SETTLE_MS } from "./chrome/DraftDiff";
import { ClaudeMdPane, forgetAway } from "./chrome/ClaudeMd";
import { forgetSkillsAway, SkillsPane } from "./chrome/Skills";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
const PROJECT = "E:/p";
let fake: Fake;

beforeEach(async () => {
  useHive.setState(initial, true);
  forgetAway();
  forgetSkillsAway();
  fake = createFake();
  setIpc(fake);
  await act(async () => {
    useHive.setState({ settings: fake.settingsState, view: { kind: "session", project: PROJECT, session: "s" } });
    await Promise.resolve();
  });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

async function claudeMd() {
  // The project's folder, which the editor reads its CLAUDE.md from.
  act(() => useHive.setState({ claudeMdOpen: PROJECT, overview: { chat: { folder: "", folders: [] }, tiles: [{ key: PROJECT, name: "p", path: "E:/p" }] } as never }));
  render(<ClaudeMdPane project={PROJECT} name="p" session="s" />);
  const pane = await screen.findByRole("region", { name: "CLAUDE.md for p" });
  await within(pane).findByRole("heading", { name: "The project" });
  fireEvent.click(within(pane).getByRole("button", { name: "Edit" }));
  return pane;
}

const typeIn = (box: HTMLElement, text: string) => fireEvent.change(box, { target: { value: text } });

describe("item 200: the CLAUDE.md editor's diff against the file", () => {
  test("Diff shows the file and the unsaved text side by side, the changed words marked", async () => {
    const pane = await claudeMd();
    const box = await within(pane).findByRole("textbox", { name: "This project's CLAUDE.md" });
    typeIn(box, "# The whole project\n");
    fireEvent.click(within(pane).getByRole("button", { name: "Diff" }));
    const diff = await within(pane).findByLabelText("The change, formatted");
    expect(within(diff).getByText("On disk")).toBeDefined();
    expect(within(diff).getByText("Unsaved")).toBeDefined();
    await waitFor(() => expect([...diff.querySelectorAll(".after mark.diff-word")].map((m) => m.textContent)).toEqual(["whole"]));
    // The editor stays beside it.
    expect(within(pane).getByRole("textbox", { name: "This project's CLAUDE.md" })).toBeDefined();
    fireEvent.click(within(pane).getByRole("button", { name: "Raw" }));
    expect(within(pane).getByLabelText("The change, raw")).toBeDefined();
  });

  test("it catches up a moment after typing stops, not at each key", async () => {
    const pane = await claudeMd();
    const box = await within(pane).findByRole("textbox", { name: "This project's CLAUDE.md" });
    fireEvent.click(within(pane).getByRole("button", { name: "Diff" }));
    expect(await within(pane).findByText("No unsaved changes.")).toBeDefined();
    vi.useFakeTimers();
    typeIn(box, "# The new project\n");
    expect(within(pane).getByText("No unsaved changes.")).toBeDefined();
    act(() => vi.advanceTimersByTime(DIFF_SETTLE_MS));
    expect(within(pane).queryByText("No unsaved changes.")).toBeNull();
    expect(within(pane).getByLabelText("The change, formatted")).toBeDefined();
  });

  test("Diff off shows the editor alone", async () => {
    const pane = await claudeMd();
    const diffButton = within(pane).getByRole("button", { name: "Diff" });
    expect(diffButton.getAttribute("aria-pressed")).toBe("false");
    expect(within(pane).queryByLabelText("The change, formatted")).toBeNull();
    fireEvent.click(diffButton);
    expect(diffButton.getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(diffButton);
    expect(within(pane).queryByText("No unsaved changes.")).toBeNull();
  });
});

describe("item 200: the skills editor's diff against the file", () => {
  test("Diff shows a skill file's unsaved text against the file", async () => {
    act(() => useHive.setState({ skillsOpen: PROJECT }));
    render(<SkillsPane project={PROJECT} name="p" />);
    const region = await screen.findByRole("region", { name: "Skills for p" });
    fireEvent.click(await within(region).findByRole("button", { name: "style" }));
    await within(region).findByRole("heading", { name: "Style" });
    fireEvent.click(within(region).getByRole("button", { name: "Edit" }));
    const box = within(region).getByRole("textbox", { name: "SKILL.md of style" });
    typeIn(box, "# Style rules");
    fireEvent.click(within(region).getByRole("button", { name: "Diff" }));
    const diff = await within(region).findByLabelText("The change, formatted");
    await waitFor(() => expect([...diff.querySelectorAll(".after mark.diff-word")].map((m) => m.textContent)).toEqual(["rules"]));
  });
});
