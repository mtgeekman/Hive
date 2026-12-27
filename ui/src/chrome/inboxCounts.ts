// The counts of the messages sessions left the user (7b.52), for the tiles, the rail and the header.

import type { InboxMessage } from "../generated/core";

/** How many of a project's messages wait on the user, by project. */
export function byProject(inbox: InboxMessage[]): Map<string, number> {
  const counts = new Map<string, number>();
  for (const m of inbox) counts.set(m.project, (counts.get(m.project) ?? 0) + 1);
  return counts;
}

export const messagesText = (n: number) => `${n} ${n === 1 ? "message" : "messages"}`;
