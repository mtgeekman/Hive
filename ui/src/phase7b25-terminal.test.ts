// Phase 7b.25, item 257 (the user's report, 2026-11-10): resizing the dock drew the terminal's
// lines twice. The shell runs on a ConPTY, which redraws its screen itself on a resize; xterm.js
// handles that only when told so (its `windowsPty` option), which Hive did not do.

import { describe, expect, test } from "vitest";
import { windowsPty } from "./terminal/terminals";

describe("what xterm.js is told of the pty", () => {
  test("on Windows, a ConPTY of the build Hive runs on; off it, nothing", () => {
    expect(windowsPty(26200)).toEqual({ backend: "conpty", buildNumber: 26200 });
    // An older build: xterm.js turns its own reflow off for it, which needs the build.
    expect(windowsPty(19045)).toEqual({ backend: "conpty", buildNumber: 19045 });
    expect(windowsPty(null)).toBeUndefined();
  });
});
