// Phase 7b.15. Item 146: a `!` command run in the CLI is one row, and Up does not bring it back.

import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, test } from "vitest";
import { ItemRow } from "./chat/ItemRow";
import { history } from "./chat/live";
import type { Item, Preview } from "./generated/core";

afterEach(() => cleanup());

const preview = (text: string): Preview => ({ text, fullLen: text.length, source: { offset: 0, len: 1, block: 0 } });
const command = (name: string, args: string, output: string | null, errors: string | null): Item => ({
  id: `command:${name}${args}`,
  pos: 0,
  time: null,
  abandoned: false,
  body: {
    kind: "command",
    name,
    args,
    output: output === null ? null : preview(output),
    errors: errors === null ? null : preview(errors),
    source: null,
  },
});

describe("a ! command (item 146)", () => {
  test("shows its line and its output, with stderr told from stdout", () => {
    const { container } = render(<ItemRow session="s" root={null} item={command("!", "git push", "main -> main", "Exit code 1")} />);
    expect(screen.getByText("! git push")).toBeTruthy();
    const [out, errors] = [...container.querySelectorAll(".command-output")];
    expect(out?.textContent).toBe("main -> main");
    expect(out?.classList.contains("failed")).toBe(false);
    expect(errors?.textContent).toBe("Exit code 1");
    expect(errors?.classList.contains("failed")).toBe(true);
  });

  test("Up leaves it out, and keeps a slash command", () => {
    const items = [command("/model", "haiku", null, null), command("!", "git push", null, null)];
    expect(history(items, undefined)).toEqual(["/model haiku"]);
  });
});
