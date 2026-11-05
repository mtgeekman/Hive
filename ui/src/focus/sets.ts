// A set of projects in the Focus view (item 207): the projects, the rail's group it is if any, and
// what its bar calls it. Its key is core's (`focus::set_key`): the group's id, else the projects'
// keys sorted behind `p:`, which is also where the store keeps its Focus view.

export type FocusSet = { projects: string[]; group: string | null; name: string };

export function setKey(set: FocusSet): string {
  return set.group ?? `p:${[...set.projects].sort().join("|")}`;
}

/** The set with `project` added, or taken out: hand-picked from then on, as no group is it. */
export function withProject(set: FocusSet, project: string, add: boolean): FocusSet {
  const projects = add ? (set.projects.includes(project) ? set.projects : [...set.projects, project]) : set.projects.filter((p) => p !== project);
  return { projects, group: null, name: `${projects.length} projects` };
}
