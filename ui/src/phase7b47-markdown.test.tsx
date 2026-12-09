// Phase 7b.47 t679 (the user's item of 2026-12-05, choices of 2026-12-08): the preview pane's
// Markdown button shows the page as a session's markdown read gets it, rendered, its headings down
// the side, and its text with Source; the page itself gives way while it shows.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  fake.pageMarkdown = {
    url: "http://localhost:5173/",
    title: "Guide",
    markdown: "# Guide\n\nRead **this**.\n\n## Install\n\nRun it.",
    cut: false,
    heads: [
      { id: "s1", level: 1, text: "Guide" },
      { id: "s2", level: 2, text: "Install" },
    ],
  };
});

afterEach(() => cleanup());

const pane = () => screen.getByRole("region", { name: "Preview" });
const markdownButton = () => within(pane()).getByRole("button", { name: "Markdown" });

async function pageShown() {
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await waitFor(() => expect(screen.getByRole("button", { name: "Preview" })).not.toBeNull());
  fireEvent.click(screen.getByRole("button", { name: "Preview" }));
  fireEvent.change(within(pane()).getByRole("textbox", { name: "Address" }), { target: { value: "http://localhost:5173/" } });
  fireEvent.click(within(pane()).getByRole("button", { name: "Go" }));
  await waitFor(() => expect(fake.preview).toMatchObject({ shown: true }));
}

describe("7b.47 t679: the preview's Markdown view", () => {
  test("shows the page as markdown, rendered, with its headings, the page hidden; off shows the page again", async () => {
    await pageShown();
    expect(markdownButton().getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(markdownButton());
    const view = await within(pane()).findByRole("region", { name: "The page as markdown" });
    await waitFor(() => expect(fake.preview.shown).toBe(false));
    expect(await within(view).findByRole("heading", { level: 2, name: "Install" })).toBeDefined();
    expect(within(view).getByText("this").tagName).toBe("STRONG");
    const outline = within(view).getByRole("navigation", { name: "Headings" });
    expect(within(outline).getAllByRole("button").map((b) => b.textContent)).toEqual(["Guide", "Install"]);
    expect(within(view).getByText(`${fake.pageMarkdown!.markdown.length} characters`)).toBeDefined();
    fireEvent.click(markdownButton());
    expect(within(pane()).queryByRole("region", { name: "The page as markdown" })).toBeNull();
    await waitFor(() => expect(fake.preview.shown).toBe(true));
  });

  test("a heading in the outline goes to its heading; Source shows the text as a session gets it", async () => {
    await pageShown();
    fireEvent.click(markdownButton());
    const view = await within(pane()).findByRole("region", { name: "The page as markdown" });
    await within(view).findByRole("heading", { level: 2, name: "Install" });
    const scrolled: string[] = [];
    for (const h of view.querySelectorAll("h1, h2")) {
      (h as HTMLElement).scrollIntoView = () => {
        scrolled.push(h.textContent ?? "");
      };
    }
    fireEvent.click(within(within(view).getByRole("navigation", { name: "Headings" })).getByRole("button", { name: "Install" }));
    expect(scrolled).toEqual(["Install"]);
    fireEvent.click(within(view).getByRole("button", { name: "Source" }));
    expect(view.querySelector("pre")?.textContent).toBe(fake.pageMarkdown!.markdown);
    expect(within(view).queryByRole("heading", { name: "Install" })).toBeNull();
  });

  test("Read again reads the page anew; a page that cannot be read says why", async () => {
    await pageShown();
    fireEvent.click(markdownButton());
    const view = await within(pane()).findByRole("region", { name: "The page as markdown" });
    await within(view).findByRole("heading", { level: 2, name: "Install" });
    fake.pageMarkdown = { ...fake.pageMarkdown!, markdown: "# Changed", heads: [{ id: "s3", level: 1, text: "Changed" }] };
    fireEvent.click(within(view).getByRole("button", { name: "Read again" }));
    expect(await within(view).findByRole("heading", { level: 1, name: "Changed" })).toBeDefined();
    expect(fake.calls.filter((c) => c.startsWith("previewMarkdown")).length).toBe(2);
    fake.pageMarkdown = null;
    fireEvent.click(within(view).getByRole("button", { name: "Read again" }));
    expect((await within(view).findByRole("alert")).textContent).toBe("The page could not be read: This tab has no page yet.");
  });

  test("with no address there is nothing to read", async () => {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(screen.getByRole("button", { name: "Preview" })).not.toBeNull());
    fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    expect((markdownButton() as HTMLButtonElement).disabled).toBe(true);
  });
});
