import { t } from '../i18n';
import type { Container } from '../ipc/contracts/core';

const labels: Record<string, string> = { running: '실행 중', paused: '일시정지됨', restarting: '재시작 중', created: '생성됨', exited: '중지됨', dead: '오류 종료' };

export const stateLabel = (state: string, fallback = state) => t(labels[state] ?? fallback);
export const isActive = (container: Pick<Container, 'state'>) => ['running', 'paused', 'restarting'].includes(container.state);
export const isStopped = (container: Pick<Container, 'state'>) => ['exited', 'created', 'dead'].includes(container.state);

export function statusDetail(container: Container): string {
  const exit = /^Exited \(([-0-9]+)\)/.exec(container.status);
  if (container.state === 'exited' && exit) return Number(exit[1]) === 0 ? t('정상 종료 (코드 0)') : t('오류 종료 (코드 {code})', { code: exit[1] });
  return stateLabel(container.state);
}
