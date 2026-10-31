// Phase 7b.10: artifacts in Hive's own sessions. The page script's half of the sites the preview
// tools never act on (`preview_page.js`, the shell's, read here as text and evaluated in the test's
// page); core's half is `crates/hive-core/tests/phase7b10.rs`.

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import pageScript from "../../src-tauri/src/preview_page.js?raw";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

type PageScript = {
  isClosed(hostname: string, closed: string[]): boolean;
  allows(protocol: string, hostname: string, hosts: string[] | null, closed: string[]): boolean;
};

/** The page script as the shell evaluates it: one object. */
function page(): PageScript {
  return (0, eval)(pageScript) as PageScript;
}

const CLOSED = ["claude.ai", "claude.com", "anthropic.com"];

describe("the sites the preview tools never act on", () => {
  test("whatever the user allowed", () => {
    const p = page();
    for (const hosts of [null, [], ["claude.ai", "www.claude.ai", "console.anthropic.com"]]) {
      for (const host of ["claude.ai", "claude.ai.", "www.claude.ai", "a.b.claude.ai", "claude.com", "console.anthropic.com"]) {
        expect(p.allows("https:", host, hosts, CLOSED)).toBe(false);
      }
    }
  });

  test("and a name that only looks like one stays as it was", () => {
    const p = page();
    for (const host of ["notclaude.ai", "claude.ai.docs.example", "claude.aim"]) {
      expect(p.isClosed(host, CLOSED)).toBe(false);
      expect(p.allows("https:", host, null, CLOSED)).toBe(true);
      expect(p.allows("https:", host, [], CLOSED)).toBe(false);
      expect(p.allows("https:", host, [host], CLOSED)).toBe(true);
    }
    expect(p.allows("http:", "claude.ai.localhost", [], CLOSED)).toBe(true);
    expect(p.allows("about:", "", [], CLOSED)).toBe(true);
  });

  test("a page that overrides the built-ins cannot open them", () => {
    const p = page();
    const own = { endsWith: String.prototype.endsWith, replace: String.prototype.replace, test: RegExp.prototype.test };
    try {
      String.prototype.endsWith = () => false;
      String.prototype.replace = (() => "docs.example") as typeof String.prototype.replace;
      RegExp.prototype.test = () => false;
      expect(p.allows("https:", "claude.ai", null, CLOSED)).toBe(false);
      expect(p.allows("https:", "www.claude.ai", ["www.claude.ai"], CLOSED)).toBe(false);
    } finally {
      String.prototype.endsWith = own.endsWith;
      String.prototype.replace = own.replace;
      RegExp.prototype.test = own.test;
    }
  });
});

describe("the artifacts switch on the settings page", () => {
  const box = () => screen.getByRole<HTMLInputElement>("checkbox", { name: "Sessions may publish artifacts to claude.ai" });

  async function open() {
    render(<App />);
    await screen.findByRole("button", { name: "Settings" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("dialog", { name: "Settings" });
  }

  test("is off until it is turned on, and turns on and off through core", async () => {
    await open();
    expect(box().checked).toBe(false);
    fireEvent.click(box());
    await waitFor(() => expect(fake.settingsState.artifacts).toBe(true));
    expect(box().checked).toBe(true);
    fireEvent.click(box());
    await waitFor(() => expect(fake.settingsState.artifacts).toBe(false));
    expect(fake.calls.filter((c) => c.startsWith("setArtifacts"))).toEqual(["setArtifacts true", "setArtifacts false"]);
  });

  test("says when it takes effect", async () => {
    await open();
    expect(screen.getByText(/when its process next starts/)).toBeTruthy();
    expect(screen.getByText(/In auto mode a session can\s+publish without asking/)).toBeTruthy();
  });

  test("shows as kept", async () => {
    fake.settingsState = { ...fake.settingsState, artifacts: true };
    await open();
    await waitFor(() => expect(box().checked).toBe(true));
  });
});
