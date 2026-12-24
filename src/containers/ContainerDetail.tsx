import { lazy, Suspense, useState, type ReactNode } from 'react';
import { ContainerDialog } from '../ContainerDialog';
import { ContainerStats } from '../ContainerStats';
import { ContainerChanges, ContainerProcesses } from '../ContainerTools';
import { Icon } from '../components';
import { portAddress, portScope, unpublishedPorts } from '../containerPorts';
import { t } from '../i18n';
import type { Container } from '../ipc/contracts/core';
import { ProgramVersion } from '../ProgramVersion';
import { Tabs } from '../ui/Tabs';
import type { ContainerAction } from './ContainerRow';
import { isActive, statusDetail } from './state';

const Logs = lazy(() => import('../ContainerLogs'));
const ContainerInspect = lazy(() => import('../ContainerInspect').then(module => ({ default: module.ContainerInspect })));
const ContainerFiles = lazy(() => import('../ContainerFiles').then(module => ({ default: module.ContainerFiles })));
const ContainerTerminal = lazy(() => import('../ContainerTerminal').then(module => ({ default: module.ContainerTerminal })));

export type DetailTab = 'details' | 'logs' | 'inspect' | 'mounts' | 'terminal' | 'files' | 'processes' | 'changes';
type Pane = Exclude<DetailTab, 'mounts'>;
const paneOf = (tab: DetailTab): Pane => tab === 'mounts' ? 'inspect' : tab;

export function ContainerDetail({ container, imageName, revision, active, streamsPaused, initialTab, busy, protectedBusy, pending, onAction, onClose }: {
  container: Container; imageName: string; revision: number; active: boolean; streamsPaused: boolean; initialTab: DetailTab;
  busy: boolean; protectedBusy: boolean; pending: boolean; onAction: (container: Container, action: ContainerAction) => void; onClose: () => void;
}) {
  const [tab, setTab] = useState<DetailTab>(initialTab);
  const [visited, setVisited] = useState<ReadonlySet<Pane>>(() => new Set([paneOf(initialTab)]));
  const select = (value: DetailTab) => { setVisited(previous => new Set(previous).add(paneOf(value))); setTab(value); };
  const shown = paneOf(tab);
  const pane = (name: Pane, className: string, content: () => ReactNode) => <div className={`detail-pane ${className}`} hidden={shown !== name}>{visited.has(name) && <Suspense fallback={<p className="loading-line" role="status">{t('화면을 여는 중…')}</p>}>{content()}</Suspense>}</div>;
  const live = (name: Pane) => shown === name && active;
  const running = isActive(container);
  const idle = !busy && !pending;

  return <ContainerDialog title={container.name} active={active} onClose={onClose}>
    <div className="detail-tabs"><Tabs pill label={t('컨테이너 작업')} value={tab} onChange={select} items={[
      ['details', t('Details')], ['logs', t('Logs')], ['inspect', t('Inspect')], ['mounts', t('Mounts')],
      ['terminal', t('Terminal')], ['files', t('Files')], ['processes', t('프로세스')], ['changes', t('바뀐 파일')],
    ]} /></div>
    {pane('inspect', '', () => <ContainerInspect container={container} revision={revision} active={live('inspect')} focusSection={tab === 'mounts' ? 'Mounts' : '전체'} />)}
    {pane('files', '', () => <ContainerFiles container={container} revision={revision} active={live('files')} />)}
    {pane('terminal', '', () => <ContainerTerminal container={container} active={live('terminal') && !streamsPaused} />)}
    {pane('logs', 'log-pane', () => <Logs container={container} revision={revision} active={live('logs') && !streamsPaused} />)}
    {pane('processes', 'detail-content', () => <ContainerProcesses container={container} active={live('processes')} />)}
    {pane('changes', 'detail-content', () => <ContainerChanges container={container} active={live('changes')} />)}
    <div className="detail-pane detail-content" hidden={shown !== 'details'}>
      <dl className="detail-meta">
        <dt>{t('상태')}</dt><dd>{statusDetail(container)}</dd>
        <dt>ID</dt><dd className="mono">{container.id}</dd>
        <dt>{t('이미지')}</dt><dd>{imageName}</dd>
        <dt>{t('포트')}</dt><dd>{container.publishedPorts?.length || unpublishedPorts(container).length ? <ul className="port-list">
          {container.publishedPorts?.map(port => <li key={`${port.ip}:${port.publicPort}/${port.protocol}`}><span className="mono">{portAddress(port)} → {port.privatePort}/{port.protocol}</span><span className="muted">{t(portScope(port))}</span></li>)}
          {unpublishedPorts(container).map(port => <li key={port}><span className="mono">{port}</span><span className="muted">{t('내 PC에 연결되지 않음 (같은 네트워크의 컨테이너만 접속)')}</span></li>)}
        </ul> : t('없음')}</dd>
        {container.composeProject && <><dt>Compose</dt><dd>{container.composeProject}</dd></>}
      </dl>
      {container.state === 'running' && <ProgramVersion id={container.id} disabled={!idle} />}
      <ContainerStats container={container} active={live('details')} embedded />
      <div className="detail-actions">
        <button className="button" disabled={protectedBusy} onClick={() => onAction(container, 'edit')}><Icon name="settings" size={15} />{t('수정…')}</button>
        {['exited', 'created'].includes(container.state) && <button className="button" disabled={!idle} onClick={() => onAction(container, 'start')}><Icon name="play" size={15} />{t('시작')}</button>}
        {container.state === 'running' && <>
          <button className="button" disabled={!idle} onClick={() => onAction(container, 'stop')}><Icon name="stop" size={15} />{t('중지')}</button>
          <button className="button" disabled={!idle} onClick={() => onAction(container, 'restart')}><Icon name="refresh" size={15} />{t('재시작')}</button>
        </>}
        <button className="button" disabled={protectedBusy} onClick={() => onAction(container, 'commit')}><Icon name="download" size={15} />{t('이미지로 저장…')}</button>
        <button className="button danger-button" disabled={protectedBusy} onClick={() => onAction(container, running ? 'force-delete' : 'delete')}><Icon name="trash" size={15} />{running ? t('강제 삭제…') : t('삭제…')}</button>
      </div>
    </div>
  </ContainerDialog>;
}
