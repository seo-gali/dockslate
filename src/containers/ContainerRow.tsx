import { metricText } from '../ContainerUsage';
import { Icon, StatusBadge, type IconName } from '../components';
import { connectionAddress, portAddress, webPort } from '../containerPorts';
import { t } from '../i18n';
import type { Container, ContainerMetric } from '../ipc/contracts/core';
import { Menu } from '../ui/Menu';
import { isActive, isStopped, stateLabel } from './state';

export type ContainerAction = 'start' | 'stop' | 'restart' | 'pause' | 'unpause' | 'kill' | 'commit' | 'edit' | 'delete' | 'force-delete';
export type PublishedPort = NonNullable<Container['publishedPorts']>[number];

function ContainerMenu({ container, busy, protectedBusy, onAction, onBrowser }: { container: Container; busy: boolean; protectedBusy: boolean; onAction: (action: ContainerAction) => void; onBrowser: () => void }) {
  const running = isActive(container);
  const paused = container.state === 'paused';
  const web = container.publishedPorts?.some(webPort);
  return <Menu label={container.name + ' · ' + t('작업')} tooltip={t('컨테이너 작업')} disabled={busy}>{close => {
    const item = (label: string, icon: IconName, run: () => void, disabled = false, danger = false, tooltip?: string) =>
      <button type="button" role="menuitem" className={danger ? 'danger' : ''} disabled={disabled} data-tooltip={tooltip} onClick={() => { close(); run(); }}><Icon name={icon} size={15} />{label}</button>;
    return <>
      {item(t('시작'), 'play', () => onAction('start'), running)}
      {item(t('중지'), 'stop', () => onAction('stop'), !running)}
      {item(t('재시작'), 'refresh', () => onAction('restart'), !running)}
      {item(t('브라우저에서 열기'), 'external', onBrowser, container.state !== 'running' || !web, false, web ? undefined : t('데이터베이스 포트는 전용 클라이언트로 연결하세요.'))}
      {item(paused ? t('다시 진행') : t('일시정지'), paused ? 'play' : 'pause', () => onAction(paused ? 'unpause' : 'pause'), container.state !== 'running' && !paused)}
      {item(t('이미지로 저장…'), 'download', () => onAction('commit'), protectedBusy)}
      {item(t('수정…'), 'settings', () => onAction('edit'), protectedBusy)}
      <div className="menu-divider" />
      {item(t('강제 종료…'), 'kill', () => onAction('kill'), !running, true)}
      {item(running ? t('강제 삭제…') : t('삭제…'), 'trash', () => onAction(running ? 'force-delete' : 'delete'), protectedBusy, true)}
    </>;
  }}</Menu>;
}

export function ContainerRow({ container, imageName, metric, checked, onCheck, selected, busy, protectedBusy, pending, onSelect, onAction, onBrowser, onCopyPort }: {
  container: Container; imageName: string; metric?: ContainerMetric; checked: boolean; onCheck: (id: string) => void; selected: boolean; busy: boolean; protectedBusy: boolean;
  pending?: 'queued' | 'running'; onSelect: (container: Container) => void; onAction: (container: Container, action: ContainerAction) => void; onBrowser: (container: Container) => void; onCopyPort: (port: PublishedPort) => void;
}) {
  const running = container.state === 'running';
  const stopped = isStopped(container);
  const paused = container.state === 'paused';
  const usage = metricText(metric, isActive(container));
  const toggle: ContainerAction = running ? 'stop' : paused ? 'unpause' : 'start';
  const toggleLabel = running ? t('중지') : paused ? t('다시 진행') : t('시작');
  return <tr data-container-id={container.id} className={selected || checked ? 'selected' : ''}>
    <td><input type="checkbox" checked={checked} disabled={busy} aria-label={t('{p1} 선택', { p1: container.name })} onChange={() => onCheck(container.id)} /></td>
    <td><button className="name-button" data-tooltip={container.name} onClick={() => onSelect(container)}>{container.name}</button></td>
    <td><StatusBadge tone={running ? 'success' : stopped ? 'muted' : 'warning'}>{stateLabel(container.state)}</StatusBadge>{pending && <span className="cell-subtext" role="status">{t(pending === 'running' ? '작업 중' : '대기 중')}</span>}</td>
    <td><span className="truncate block" data-tooltip={imageName}>{imageName}</span></td>
    <td className="mono">{container.publishedPorts?.length
      ? <span className="port-endpoints">{container.publishedPorts.map(port => <button key={port.privatePort + ':' + port.publicPort + ':' + port.protocol + ':' + port.ip} className="inline-link port-endpoint" disabled={busy} onClick={() => onCopyPort(port)} data-tooltip={t('연결 주소 복사') + ': ' + connectionAddress(port)} aria-label={t('연결 주소 복사') + ': ' + connectionAddress(port)}>{portAddress(port) + ' → ' + port.privatePort + '/' + port.protocol}</button>)}</span>
      : container.ports || t('없음')}</td>
    <td>{usage.cpu}</td>
    <td>{usage.memory}{usage.memoryPercent && <span className="cell-subtext">{usage.memoryPercent}</span>}</td>
    <td className="cell-actions">
      <button className={`icon-button${pending ? ' pending' : ''}`} disabled={busy || (!running && !stopped && !paused)} data-tooltip={toggleLabel} aria-label={`${container.name} ${toggleLabel}`} onClick={() => onAction(container, toggle)}><Icon name={pending ? 'refresh' : running ? 'stop' : 'play'} size={16} /></button>
      <ContainerMenu container={container} busy={busy} protectedBusy={protectedBusy} onAction={action => onAction(container, action)} onBrowser={() => onBrowser(container)} />
    </td>
  </tr>;
}
