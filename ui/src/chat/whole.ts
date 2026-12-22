// A payload's whole text, read from disk when its row's preview was cut.

import { useEffect } from "react";
import type { Preview } from "../generated/core";
import { sourceKey, useHive } from "../store";

const encoder = new TextEncoder();

export function utf8Bytes(text: string): number {
  return encoder.encode(text).length;
}

/** A preview's whole text: the preview itself when it was not cut, else read from disk. */
export function useWhole(session: string, preview: Preview | null): { text: string | null; problem: string | null } {
  const key = preview ? sourceKey(session, preview.source) : "";
  const whole = useHive((s) => (preview ? s.payloads[key] : undefined));
  const load = useHive((s) => s.loadPayload);
  const cut = preview !== null && preview.fullLen > utf8Bytes(preview.text);
  useEffect(() => {
    if (preview && cut && whole === undefined) load(session, preview.source);
  }, [session, preview, cut, whole, load]);
  if (!preview) return { text: null, problem: null };
  if (!cut) return { text: preview.text, problem: null };
  if (whole?.state === "done") return { text: whole.value.kind === "text" ? whole.value.text : null, problem: null };
  if (whole?.state === "failed") return { text: null, problem: whole.error };
  return { text: null, problem: null };
}
