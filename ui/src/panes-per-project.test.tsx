// The preview and the active agents pane are open or closed per project (the user, 2026-11-09):
// before, one flag held either open beside every project's sessions.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { agentsPaneOpen, previewIsOpen, useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const key = (name: string) => `E:\\dev\\${name}`;
const preview = () => screen.queryByRole("region", { name: "Preview" });
const agents = () => screen.queryByRole("region", { name: /^Active agents/ });

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

async function show(name: string) {
  act(() => useHive.getState().openProject(key(name)));
  await waitFor(() => {
    const view = useHive.getState().view;
    expect(view.kind === "session" && view.project === key(name)).toBe(true);
  });
}

describe("each project keeps its own side pane", () => {
  test("agents open in one and the preview in another each come back with their project", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    fireEvent.click(screen.getByRole("button", { name: /^Active agents/ }));
    expect(await screen.findByRole("region", { name: /^Active agents/ })).toBeTruthy();

    // Another project shows neither until it opens one of its own.
    await show("atlas");
    expect(agents()).toBeNull();
    expect(preview()).toBeNull();
    expect(screen.getByRole("button", { name: /^Active agents/ }).getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    expect(preview()).toBeTruthy();

    // A third, with nothing opened, still shows neither.
    await show("beacon");
    expect(preview()).toBeNull();
    expect(previewIsOpen(useHive.getState())).toBe(false);

    await show("cinder");
    expect(agents()).toBeTruthy();
    expect(preview()).toBeNull();
    expect(agentsPaneOpen(useHive.getState())).toBe(true);

    await show("atlas");
    expect(preview()).toBeTruthy();
    expect(agents()).toBeNull();
    expect(previewIsOpen(useHive.getState())).toBe(true);

    // Closing atlas's leaves cinder's as it was.
    act(() => useHive.getState().setPreviewOpen(false));
    expect(preview()).toBeNull();
    await show("cinder");
    expect(agents()).toBeTruthy();
  });

  test("a session's page in a project not in view opens that project's preview, not this one's", async () => {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    act(() => fake.emitPreviewDriven(key("beacon"), "http://localhost:4000/"));
    await waitFor(() => expect(fake.keptUrl(key("beacon"))).toBe("http://localhost:4000/"));
    expect(preview()).toBeNull();
    expect(useHive.getState().sidePane).toEqual({ [key("beacon")]: "preview" });
    await show("beacon");
    expect(preview()).toBeTruthy();
  });

  test("the last tab closed in another project closes that project's preview only", async () => {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    act(() => fake.emitPreviewDriven(key("beacon"), "http://localhost:4000/"));
    await waitFor(() => expect(useHive.getState().previewTabs[key("beacon")]?.tabs.length).toBe(1));
    const tab = useHive.getState().previewTabs[key("beacon")]!.tabs[0]!.id;
    await act(() => useHive.getState().closePreviewTab(key("beacon"), tab));
    expect(useHive.getState().sidePane).toEqual({ [key("atlas")]: "preview" });
    expect(preview()).toBeTruthy();
  });
});
