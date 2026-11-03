// When a message or a tool call was written (item 167): local time, with the date when it is not
// today, and the whole date and time on hover. The transcript holds every one of these times.

import { clockTime } from "./format";

export function RowTime({ time }: { time: string | null | undefined }) {
  const shown = clockTime(time ?? null);
  if (shown === null) return null;
  return (
    <time className="row-time mono" dateTime={time!} title={new Date(time!).toLocaleString()}>
      {shown}
    </time>
  );
}
