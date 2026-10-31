// Phase 7b.11, small items in the UI: the shared copy button (item 80) and the fake's search
// offsets (item 82).

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, test } from "vitest";
import { CopyButton } from "./chrome/CopyButton";
import { searchItems } from "./fake";
import type { Item } from "./generated/core";

afterEach(cleanup);

function clipboard(writeText: ((text: string) => Promise<void>) | undefined) {
  Object.defineProperty(navigator, "clipboard", { value: writeText ? { writeText } : undefined, configurable: true });
}

describe("item 80: the copy button", () => {
  test("copies the text and says so for a moment", async () => {
    const wrote: string[] = [];
    clipboard(async (text) => void wrote.push(text));
    render(<CopyButton text="the line" className="button" holdMs={20} />);
    fireEvent.click(screen.getByRole("button", { name: "Copy" }));
    expect(await screen.findByRole("button", { name: "Copied" })).toBeDefined();
    expect(wrote).toEqual(["the line"]);
    await waitFor(() => expect(screen.getByRole("button", { name: "Copy" })).toBeDefined());
  });

  test("says so when the clipboard refuses", async () => {
    clipboard(() => Promise.reject(new Error("denied")));
    render(<CopyButton text="the line" className="button" holdMs={20} />);
    fireEvent.click(screen.getByRole("button", { name: "Copy" }));
    expect(await screen.findByRole("button", { name: "Could not copy" })).toBeDefined();
    await waitFor(() => expect(screen.getByRole("button", { name: "Copy" })).toBeDefined());
  });

  test("says so where there is no clipboard", async () => {
    clipboard(undefined);
    render(<CopyButton text="the line" className="button" holdMs={20} />);
    fireEvent.click(screen.getByRole("button", { name: "Copy" }));
    expect(await screen.findByRole("button", { name: "Could not copy" })).toBeDefined();
  });

  test("with nothing to copy it is disabled, and its label is its own", () => {
    render(<CopyButton text={null} label="Copy the input" className="button" />);
    expect((screen.getByRole("button", { name: "Copy the input" }) as HTMLButtonElement).disabled).toBe(true);
  });

  test("a label for the reader stays as the word changes", async () => {
    clipboard(async () => undefined);
    render(<CopyButton text="x" className="button" holdMs={20} ariaLabel="Copy the command line" />);
    const button = screen.getByRole("button", { name: "Copy the command line" });
    await act(async () => void fireEvent.click(button));
    expect(button.textContent).toBe("Copied");
    expect(button.getAttribute("aria-label")).toBe("Copy the command line");
  });
});

describe("item 82: the fake finds as core does", () => {
  const prompt = (text: string): Item => ({
    id: "p",
    pos: 0,
    time: null,
    abandoned: false,
    body: { kind: "prompt", text, attachments: [], queued: false, source: null },
  });

  test("by the text as it is, where a character's lowercase is longer", () => {
    const dotted = String.fromCodePoint(0x130);
    const found = searchItems([prompt(`${dotted}${dotted} needle after`)], "NEEDLE", true);
    expect(found.total).toBe(1);
    expect(found.hits[0]?.found).toBe("needle");
    expect(found.hits[0]?.before).toBe(`${dotted}${dotted} `);
    expect(found.hits[0]?.after).toBe(" after");
  });

  test("a query's regex characters are only characters", () => {
    expect(searchItems([prompt("a.b axb")], "a.b", true).total).toBe(1);
  });
});
