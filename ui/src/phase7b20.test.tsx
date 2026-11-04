// Phase 7b.20: the twentieth dogfooding batch.

import { describe, expect, test } from "vitest";

import { isShellBlock } from "./chat/runLines";

describe("item 186: Run on a code block", () => {
  test("a block with no label is not taken for a shell: it is mostly prose or output", () => {
    // The user's report: release notes in a fence with no label, each line with a Run.
    expect(isShellBlock(null)).toBe(false);
    expect(isShellBlock("text")).toBe(false);
  });

  test("a block labelled as a shell still is", () => {
    for (const label of ["bash", "sh", "shell", "zsh", "powershell", "pwsh", "ps1", "cmd", "bat", "batch"]) expect(isShellBlock(label)).toBe(true);
  });
});
