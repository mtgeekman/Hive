import { useEffect, useState } from "react";

/**
 * The time, refreshed every `everyMs` (a minute by default: enough for "5m ago" labels and the
 * activity fade; the Focus view's running side jobs count seconds).
 */
export function useNow(everyMs = 60_000): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), everyMs);
    return () => clearInterval(timer);
  }, [everyMs]);
  return now;
}
