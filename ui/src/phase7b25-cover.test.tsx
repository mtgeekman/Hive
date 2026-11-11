// The user's report (2026-11-11): the Commands quick menu showed behind the page in the preview.
// A page is a native window over Hive's own page, so anything drawn over the preview must hide it
// (`previewCovered`); the quick menus (Commands, the header's More, the terminal's shell picker)
// set `quickMenu`, which it did not read.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { previewCovered, useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const key = (name: string) => `E:\\dev\\${name}`;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

describe("a quick menu over the preview", () => {
  test("hides the page while it is open, and shows it again once closed", async () => {
    fake.settingsState = { ...fake.settingsState, previews: { [key("atlas")]: "http://localhost:3000/" } };
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    fireEvent.click(await screen.findByRole("button", { name: "Preview" }));
    await waitFor(() => expect(fake.preview.shown).toBe(true));
    fireEvent.click(screen.getByRole("button", { name: "Run a command" }));
    await screen.findByRole("menu", { name: "Run a command" });
    expect(previewCovered(useHive.getState())).toBe(true);
    await waitFor(() => expect(fake.preview.shown).toBe(false));
    fireEvent.keyDown(within(screen.getByRole("menu", { name: "Run a command" })).getAllByRole("menuitem")[0]!, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu", { name: "Run a command" })).toBeNull());
    expect(previewCovered(useHive.getState())).toBe(false);
    await waitFor(() => expect(fake.preview.shown).toBe(true));
  });
});
