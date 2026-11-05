// The conversation's look as the settings page set it (Phase 7b.5): its typeface, its text size,
// its background and (item 189) how wide it runs, as custom properties on the conversation alone (decided 2026-10-27: the
// rail, panels and Hive view keep the app's ground).

import type { CSSProperties } from "react";
import type { Settings } from "../generated/core";

/** The faces Hive bundles (`@fontsource`), offered first on the settings page. */
export const BUNDLED_FONTS = ["Atkinson Hyperlegible", "IBM Plex Sans", "IBM Plex Mono", "Space Grotesk"];
/** The conversation's face when none is chosen, and what a chosen one falls back to. */
export const READ_FONT = "Atkinson Hyperlegible";
/** The conversation's text size when none is chosen, in pixels. */
export const READ_SIZE = 15.5;
/** The conversation's background when none is chosen: the app's ground (`--ground`). */
export const READ_GROUND = "#0d1015";

/** The custom properties the conversation takes; none for a setting left at its default. */
export function chatLook(settings: Settings | null): CSSProperties {
  const look: Record<string, string> = {};
  if (settings?.chatFont) look["--font-read"] = `"${settings.chatFont}", "${READ_FONT}", system-ui, sans-serif`;
  if (settings?.chatFontSize) look["--chat-size"] = `${settings.chatFontSize}px`;
  if (settings?.chatGround) look["--chat-ground"] = settings.chatGround;
  // The share of the way from the column to the pane's full width, which `.chat-line` scales by.
  if (settings?.chatWidth) look["--chat-width"] = String(settings.chatWidth / 1000);
  return look as CSSProperties;
}

/** A colour's relative luminance (WCAG 2), from `#rrggbb`. */
function luminance(colour: string): number {
  const channel = (at: number) => {
    const c = parseInt(colour.slice(at, at + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5);
}

/** The contrast ratio between two `#rrggbb` colours (WCAG 2): 1 to 21. */
export function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (hi + 0.05) / (lo + 0.05);
}

/** The reply text's colour (`.reply-body`), the lightest-on-dark the ground must carry. */
export const REPLY_TEXT = "#cdd3da";
/** The contrast below which the settings page warns that text may be hard to read (WCAG AA). */
export const READABLE = 4.5;
