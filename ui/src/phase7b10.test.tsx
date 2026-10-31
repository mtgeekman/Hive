// Phase 7b.10: artifacts in Hive's own sessions. The page script's half of the sites the preview
// tools never act on (`preview_page.js`, the shell's, read here as text and evaluated in the test's
// page); core's half is `crates/hive-core/tests/phase7b10.rs`.

import { describe, expect, test } from "vitest";
import pageScript from "../../src-tauri/src/preview_page.js?raw";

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
