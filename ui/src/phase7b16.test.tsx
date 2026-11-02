// Phase 7b.16. Item 150: a site card about a page already open says what allowing it reaches.

import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, test } from "vitest";
import { SiteRow } from "./chat/LiveRows";
import type { SiteCard } from "./generated/core";

afterEach(() => cleanup());

const card = (onPage: boolean): SiteCard => ({
  requestId: "r1",
  host: "example.localhost",
  url: "http://example.localhost/settings",
  sinceMs: 0,
  onPage,
});

describe("a site card (item 150)", () => {
  test("about a page already open, it asks to read and use it and warns what that reaches", () => {
    render(<SiteRow session="s" card={card(true)} />);
    const row = screen.getByRole("region", { name: "Let this session read and use example.localhost?" });
    expect(row.textContent).toContain("http://example.localhost/settings");
    expect(row.textContent).toContain("signed in as you are");
    expect(row.textContent).toContain("every page of example.localhost");
    expect(screen.getByRole("button", { name: "Allow example.localhost" })).toBeTruthy();
  });

  test("about a page to open, it says what it always did", () => {
    render(<SiteRow session="s" card={card(false)} />);
    const row = screen.getByRole("region", { name: "Open example.localhost in the preview?" });
    expect(row.textContent).toContain("asked to open a page");
    expect(row.textContent).not.toContain("signed in");
  });
});
