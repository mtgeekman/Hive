// The Commands dialog's sections (Phase 7b.15, item 145). A section is only a name on its commands:
// the commands with none come first, under no header, then each section where its first command
// stands, so a section has no place of its own to keep and one with no commands left is gone.

import type { ProjectCommand } from "../generated/core";
import { movedPins } from "../chat/railRules";

export type CommandGroup = { section: string | null; commands: ProjectCommand[] };

/** A command's section as the dialog reads it: a hand-edited empty name is none. */
export const sectionOf = (command: ProjectCommand): string | null => command.section || null;

/** The commands by section, those with none first; each list in the order kept. */
export function groupsOf(commands: ProjectCommand[]): CommandGroup[] {
  const none: CommandGroup = { section: null, commands: [] };
  const named = new Map<string, CommandGroup>();
  for (const command of commands) {
    const section = sectionOf(command);
    if (section === null) {
      none.commands.push(command);
      continue;
    }
    const group = named.get(section);
    if (group) group.commands.push(command);
    else named.set(section, { section, commands: [command] });
  }
  return [...(none.commands.length > 0 ? [none] : []), ...named.values()];
}

export const inOrder = (groups: CommandGroup[]): ProjectCommand[] => groups.flatMap((g) => g.commands);

/** `command` in `section`, with no field at all for none, as core writes it. */
export function inSection(command: ProjectCommand, section: string | null): ProjectCommand {
  const rest = { ...command };
  delete rest.section;
  return section === null ? rest : { ...rest, section };
}

/** What a drag lands before: a row or a section's header, by these keys; `null` is the end. */
export const rowKey = (name: string) => `row:${name}`;
export const sectionKey = (section: string) => `section:${section}`;

/**
 * The commands with `name` dropped before `before`. Before a row, it joins that row's section;
 * before a header, it ends the section above, or has none above the first; at the end, it ends
 * the last. So a command leaves every section by landing above the first header.
 */
export function commandDropped(commands: ProjectCommand[], name: string, before: string | null): ProjectCommand[] {
  const moved = commands.find((c) => c.name === name);
  if (!moved || before === rowKey(name)) return commands;
  const groups = groupsOf(commands);
  const left = groups.map((g) => ({ ...g, commands: g.commands.filter((c) => c.name !== name) }));
  if (before === null) {
    const last = left[left.length - 1]!;
    last.commands.push(inSection(moved, last.section));
    return inOrder(left);
  }
  for (const group of left) {
    const at = group.commands.findIndex((c) => rowKey(c.name) === before);
    if (at < 0) continue;
    group.commands.splice(at, 0, inSection(moved, group.section));
    return inOrder(left);
  }
  const header = groups.findIndex((g) => g.section !== null && sectionKey(g.section) === before);
  if (header < 0) return commands;
  if (header === 0) return [inSection(moved, null), ...inOrder(left)];
  const above = left[header - 1]!;
  above.commands.push(inSection(moved, above.section));
  return inOrder(left);
}

/** The sections' names, in the order shown. */
export const sectionsOf = (commands: ProjectCommand[]): string[] =>
  groupsOf(commands).flatMap((g) => (g.section === null ? [] : [g.section]));

/** The commands with `section` moved before the section `before`, or to the end. */
export function sectionMoved(commands: ProjectCommand[], section: string, before: string | null): ProjectCommand[] {
  const order = movedPins(sectionsOf(commands), section, before);
  const groups = groupsOf(commands);
  const rest = groups.filter((g) => g.section === null);
  const named = order.flatMap((name) => groups.filter((g) => g.section === name));
  return inOrder([...rest, ...named]);
}
