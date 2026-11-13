// Phase 7b.31: a limit on how many sessions run at once on a local server (the user's request,
// 2026-11-12), set on the server's entry in Settings' Local models. Empty is no limit; core
// enforces it (engine `room_on_server`).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { SettingsPage } from "./chrome/Settings";
import { createFake, type Fake } from "./fake";
import type { LocalServer } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;
const QWEN: LocalServer = { id: "qwen", name: "Qwen on llama", url: "http://localhost:8080", model: "qwen3-coder", context: 262144, sessions: null };

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

function open(servers: LocalServer[]) {
  fake.settingsState = { ...fake.settingsState, localServers: servers };
  act(() => useHive.setState({ settings: fake.settingsState, settingsSection: "local" }));
  render(<SettingsPage />);
}

const input = (name: string) => screen.getByLabelText<HTMLInputElement>(name);
const kept = () => fake.settingsState.localServers.find((s) => s.id === "qwen")!;

describe("a server's sessions at once", () => {
  test("is saved, shown on the server's entry, and emptied back to no limit", async () => {
    open([QWEN]);
    const list = screen.getByRole("list", { name: "Local model servers" });
    expect(list.textContent).not.toContain("at once");
    fireEvent.click(within(list).getByRole("button", { name: "Edit" }));
    expect(input("Sessions at once").value).toBe("");
    expect(input("Sessions at once").placeholder).toBe("no limit");
    fireEvent.change(input("Sessions at once"), { target: { value: " 3 " } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(kept().sessions).toBe(3));
    await waitFor(() => expect(screen.getByRole("list", { name: "Local model servers" }).textContent).toContain("3 at once"));

    fireEvent.click(within(screen.getByRole("list", { name: "Local model servers" })).getByRole("button", { name: "Edit" }));
    expect(input("Sessions at once").value).toBe("3");
    fireEvent.change(input("Sessions at once"), { target: { value: "" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(kept().sessions).toBeNull());
  });

  test("a number that is not whole is refused before it is saved", async () => {
    open([QWEN]);
    fireEvent.click(within(screen.getByRole("list", { name: "Local model servers" })).getByRole("button", { name: "Edit" }));
    fireEvent.change(input("Sessions at once"), { target: { value: "two" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect((await screen.findByRole("alert")).textContent).toContain("Sessions at once is a whole number");
    expect(fake.calls.some((c) => c.startsWith("saveLocalServer"))).toBe(false);
  });
});
