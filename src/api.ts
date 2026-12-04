export { backend } from './ipc/client';
export type * from './ipc/contracts/core';
export { useBackendQuery, useContainerMetrics, updateContainerStatuses, refreshDashboard, refreshDashboardAfterMutation, refreshDockerChanges, useDockerEvents } from './queries';
