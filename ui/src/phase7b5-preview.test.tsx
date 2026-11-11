// Phase 7b.5, item 33 (enhancement preview-pane): a Preview button in a session's project header
// opens a browser pane beside the chat for an http or https address the user gives (decided
// 2026-10-27), each project keeping its last one; the shell's page is shown over the pane's
// surface and hidden whenever something covers the window or the pane goes.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { previewable, useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

const key = (name: string) => `E:\\dev\\${name}`;
const pane = () => screen.queryByRole("region", { name: "Preview" });
const previewButton = () => screen.getByRole("button", { name: "Preview" });
const address = () => within(pane()!).getByRole("textbox", { name: "Address" }) as HTMLInputElement;
const shows = () => fake.calls.filter((c) => c.startsWith("previewShow"));
const hides = () => fake.calls.filter((c) => c === "previewHide").length;

async function session(name = "atlas") {
  render(<App />);
  fireEvent.click(await findTile(name));
  await waitFor(() => expect(previewButton()).not.toBeNull());
}

async function openPane() {
  fireEvent.click(previewButton());
  await waitFor(() => expect(pane()).not.toBeNull());
  return pane()!;
}

function goTo(url: string) {
  fireEvent.change(address(), { target: { value: url } });
  fireEvent.click(within(pane()!).getByRole("button", { name: "Go" }));
}

describe("the preview pane", () => {
  test("the Preview button opens and closes it", async () => {
    await session();
    expect(pane()).toBeNull();
    expect(previewButton().getAttribute("aria-pressed")).toBe("false");
    await openPane();
    expect(previewButton().getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(previewButton());
    expect(pane()).toBeNull();
  });

  test("with no address kept it says what to do and shows no page", async () => {
    await session();
    const p = await openPane();
    expect(within(p).getByText(/Type an address above/)).not.toBeNull();
    await act(async () => {});
    expect(shows()).toEqual([]);
    expect(fake.preview.shown).toBe(false);
  });

  test("an address given loads in the page and is kept for the project", async () => {
    await session();
    await openPane();
    goTo("  http://localhost:5173/  ");
    await waitFor(() => expect(fake.preview).toMatchObject({ shown: true, url: "http://localhost:5173/" }));
    expect(fake.keptUrl(key("atlas"))).toBe("http://localhost:5173/");
    expect(within(pane()!).queryByText(/Type an address above/)).toBeNull();
  });

  test("an address that is not http or https is refused, and nothing is sent", async () => {
    await session();
    await openPane();
    // A file opens since item 251; another scheme is still refused.
    for (const bad of ["ftp://files.example/x", "localhost:5173", "javascript:alert(1)"]) {
      goTo(bad);
      expect(within(pane()!).getByRole("alert").textContent).toContain("http or https");
    }
    await act(async () => {});
    expect(fake.calls.filter((c) => c.startsWith("previewOpenTab") || c.startsWith("previewTabUrl"))).toEqual([]);
    expect(shows()).toEqual([]);
  });

  test("a project's kept address loads when the pane opens", async () => {
    fake.settingsState = { ...fake.settingsState, previews: { [key("atlas")]: "http://localhost:3000/" } };
    await session();
    await openPane();
    await waitFor(() => expect(fake.preview).toMatchObject({ shown: true, url: "http://localhost:3000/" }));
    expect(address().value).toBe("http://localhost:3000/");
  });

  test("hidden while the settings page, Ctrl K, the close dialog or an image covers the window, shown after", async () => {
    fake.settingsState = { ...fake.settingsState, previews: { [key("atlas")]: "http://localhost:3000/" } };
    await session();
    await openPane();
    await waitFor(() => expect(fake.preview.shown).toBe(true));
    const covers: [string, () => void, () => void][] = [
      ["settings", () => useHive.getState().setSettingsOpen(true), () => useHive.getState().setSettingsOpen(false)],
      ["palette", () => useHive.getState().setPaletteOpen(true), () => useHive.getState().setPaletteOpen(false)],
      ["close dialog", () => useHive.setState({ closeAsked: { sessions: true, terminals: [], remote: false, unsaved: false } }), () => useHive.setState({ closeAsked: null })],
      ["image", () => useHive.setState({ image: { session: "s", image: { session: "s", source: { kind: "prompt", item: "i", part: 0 } }, label: "x" } as never }), () => useHive.setState({ image: null })],
    ];
    for (const [name, cover, uncover] of covers) {
      act(cover);
      await waitFor(() => expect(fake.preview.shown, name).toBe(false));
      act(uncover);
      await waitFor(() => expect(fake.preview.shown, name).toBe(true));
    }
    // Shown again without loading the page again.
    expect(new Set(shows())).toEqual(new Set(["previewShow http://localhost:3000/"]));
  });

  test("closing the pane or leaving the session hides the page", async () => {
    fake.settingsState = { ...fake.settingsState, previews: { [key("atlas")]: "http://localhost:3000/" } };
    await session();
    await openPane();
    await waitFor(() => expect(fake.preview.shown).toBe(true));
    fireEvent.click(within(pane()!).getByRole("button", { name: "Close the preview" }));
    await waitFor(() => expect(fake.preview.shown).toBe(false));
    await openPane();
    await waitFor(() => expect(fake.preview.shown).toBe(true));
    act(() => useHive.getState().back());
    await waitFor(() => expect(fake.preview.shown).toBe(false));
    expect(hides()).toBeGreaterThanOrEqual(2);
  });

  test("a link followed in the page shows in the bar and is kept for the project", async () => {
    fake.settingsState = { ...fake.settingsState, previews: { [key("atlas")]: "http://localhost:3000/" } };
    await session();
    await openPane();
    await waitFor(() => expect(fake.preview.shown).toBe(true));
    act(() => fake.emitPreviewUrl("http://localhost:3000/docs"));
    await waitFor(() => expect(address().value).toBe("http://localhost:3000/docs"));
    await waitFor(() => expect(fake.keptUrl(key("atlas"))).toBe("http://localhost:3000/docs"));
  });

  test("Back, Forward and Reload go in the page's history; Open in browser opens the address", async () => {
    fake.settingsState = { ...fake.settingsState, previews: { [key("atlas")]: "http://localhost:3000/" } };
    await session();
    const p = await openPane();
    await waitFor(() => expect(fake.preview.shown).toBe(true));
    for (const name of ["Back", "Forward", "Reload"]) fireEvent.click(within(p).getByRole("button", { name }));
    fireEvent.click(within(p).getByRole("button", { name: "Open in browser" }));
    await waitFor(() => expect(fake.calls).toContain("openLink http://localhost:3000/"));
    expect(fake.calls.filter((c) => c.startsWith("previewGo"))).toEqual(["previewGo back", "previewGo forward", "previewGo reload"]);
  });

  test("another project's session shows that project's own address", async () => {
    fake.settingsState = {
      ...fake.settingsState,
      previews: { [key("atlas")]: "http://localhost:3000/", [key("beacon")]: "http://localhost:4000/" },
    };
    await session("atlas");
    await openPane();
    await waitFor(() => expect(fake.preview.url).toBe("http://localhost:3000/"));
    act(() => useHive.getState().openProject(key("beacon")));
    // Each project keeps its own pane open or closed (the user, 2026-11-09): beacon's is closed.
    await waitFor(() => expect(fake.preview.shown).toBe(false));
    expect(pane()).toBeNull();
    await openPane();
    await waitFor(() => expect(fake.preview.url).toBe("http://localhost:4000/"));
    expect(address().value).toBe("http://localhost:4000/");
    // A project with none kept: the bar is empty, the page hidden, and the word shows.
    act(() => useHive.getState().openProject(key("cinder")));
    await openPane();
    await waitFor(() => expect(fake.preview.shown).toBe(false));
    expect(address().value).toBe("");
    expect(within(pane()!).getByText(/Type an address above/)).not.toBeNull();
  });
});

describe("previewable", () => {
  test("is http or https with something after the scheme and no spaces", () => {
    expect(previewable("http://localhost:5173")).toBe(true);
    expect(previewable(" HTTPS://example.localhost/x ")).toBe(true);
    // A file is previewable since item 251 (phase7b25-files.test.tsx); another scheme is not.
    for (const no of ["", "http://", "localhost:5173", "ftp://files.example/x", "http://localhost b"]) expect(previewable(no)).toBe(false);
  });
});
