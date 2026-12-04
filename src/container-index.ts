import type { Container } from './ipc/contracts/core';

function addToGroup(groups: Map<string, Container[]>, project: string, container: Container) {
  const members = groups.get(project);
  if (members) members.push(container);
  else groups.set(project, [container]);
}

export function indexContainers(containers: readonly Container[]) {
  const byId = new Map<string, Container>();
  const byProject = new Map<string, Container[]>();

  for (const container of containers) {
    if (!byId.has(container.id)) byId.set(container.id, container);
    if (container.composeProject) addToGroup(byProject, container.composeProject, container);
  }

  return { byId, byProject };
}

export function groupVisibleContainers(containers: readonly Container[]) {
  const groups = new Map<string, Container[]>();
  for (const container of containers) addToGroup(groups, container.composeProject ?? '', container);
  return [...groups].sort(([left], [right]) => left.localeCompare(right));
}
