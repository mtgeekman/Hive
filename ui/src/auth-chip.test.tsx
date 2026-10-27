// The header's auth chip: what Hive's sessions bill, as `claude auth status` says, in every view,
// so an API key in their environment is in sight (it made /compact fail with "Invalid API key"
// while a terminal `claude`, which had been told to skip that key, used the claude.ai login).

import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake } from "./fake";
import type { LoginState } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();

beforeEach(() => useHive.setState(initial, true));
afterEach(() => cleanup());

async function header(login: LoginState) {
  setIpc(createFake({ cli: { version: { kind: "tested", version: "2.1.296" }, login } }));
  render(<App />);
  await findTile("cinder");
  return screen.getByRole("banner");
}

const loggedIn = (method: string | null, keySource: string | null, plan: string | null): LoginState => ({
  kind: "loggedIn",
  method,
  keySource,
  plan,
});

describe("the auth chip", () => {
  test("the claude.ai login shows its plan", async () => {
    const bar = await header(loggedIn("claude.ai", null, "max"));
    const chip = bar.querySelector(".chip.auth")!;
    expect(chip.textContent).toBe("Max plan");
    expect(chip.getAttribute("title")).toContain("claude.ai login");
    expect(chip.classList.contains("key")).toBe(false);
  });

  test("an API key shows where it comes from, marked", async () => {
    const bar = await header(loggedIn("api_key", "ANTHROPIC_API_KEY", null));
    const chip = bar.querySelector(".chip.auth")!;
    expect(chip.textContent).toBe("API key · ANTHROPIC_API_KEY");
    expect(chip.getAttribute("title")).toContain("bill the API key from ANTHROPIC_API_KEY");
    expect(chip.classList.contains("key")).toBe(true);
  });

  test("what the CLI does not name is said plainly; another method shows as the CLI names it", async () => {
    let bar = await header(loggedIn("claude.ai", null, null));
    expect(bar.querySelector(".chip.auth")!.textContent).toBe("claude.ai login");
    cleanup();
    useHive.setState(initial, true);
    bar = await header(loggedIn("api_key", null, null));
    expect(bar.querySelector(".chip.auth")!.textContent).toBe("API key");
    cleanup();
    useHive.setState(initial, true);
    bar = await header(loggedIn("oauth_token", null, null));
    expect(bar.querySelector(".chip.auth")!.textContent).toBe("oauth_token");
    cleanup();
    useHive.setState(initial, true);
    bar = await header(loggedIn(null, null, null));
    expect(bar.querySelector(".chip.auth")!.textContent).toBe("Logged in");
  });

  test("no chip until the CLI says it is logged in", async () => {
    const bar = await header({ kind: "loggedOut" });
    expect(bar.querySelector(".chip.auth")).toBeNull();
  });
});
