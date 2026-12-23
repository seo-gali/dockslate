import { lazy, Suspense, useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { listen } from '@tauri-apps/api/event';
import { backend, type EngineStatus, useBackendQuery, useDockerEvents } from './api';
import { ErrorNotice, Icon, RefreshButton, StatePanel, StatusBadge, errorMessage, type IconName } from './components';
const Overview = lazy(() => import('./pages/Overview').then(module => ({ default: module.default })));
const Containers = lazy(() => import('./pages/Containers').then(module => ({ default: module.default })));
const Images = lazy(() => import('./pages/Images').then(module => ({ default: module.default })));
const Resources = lazy(() => import('./pages/Resources').then(module => ({ default: module.default })));
import { useComposeImport } from './ComposeImport';
import { t, useLanguage } from './i18n';
const Builds = lazy(() => import('./pages/Builds').then(module => ({ default: module.default })));
import { useImageBuild } from './ImageBuild';
const DiskManager = lazy(() => import('./pages/DiskManager').then(module => ({ default: module.default })));
const Settings = lazy(() => import('./pages/Settings').then(module => ({ default: module.default })));
import { useDockSlateRuntime } from './runtime';
import { useStartupSettings } from './startup';
import { pendingCompaction } from './compactionIntent';
const EngineSetup = lazy(() => import('./EngineSetup'));
import type { RunResult } from './ImageRun';
export interface ContainerOpenRequest extends RunResult { sequence: number }
export interface ContainerShowRequest { id: string; tab: 'details' | 'logs' | 'terminal'; sequence: number }

export type Page = 'Overview' | 'Containers' | 'Images' | 'Resources' | 'Builds' | 'Disk Manager' | 'Settings';
export interface EngineProps {
  engine: EngineStatus | null;
  engineLoading: boolean;
  engineError: string | null;
  reloadEngine: () => Promise<void>;
  openRuntimeSettings?: () => void;
  active?: boolean;
  language?: 'ko' | 'en';
  mutationBlocked?: boolean;
}

const menu: { page: Page; icon: IconName }[] = [
  { page: 'Overview', icon: 'overview' },
  { page: 'Containers', icon: 'containers' },
  { page: 'Images', icon: 'images' },
  { page: 'Resources', icon: 'disk' },
  { page: 'Builds', icon: 'images' },
  { page: 'Disk Manager', icon: 'disk' },
  { page: 'Settings', icon: 'settings' },
];

export function engineLabel(engine: EngineStatus | null, loading = false): string {
  if (loading && !engine) return t('연결 확인 중');
  if (!engine) return t('백엔드 연결 실패');
  return t({ connected: 'Connected', busy: '작업 중', unavailable: 'Disconnected', unsupported: '지원하지 않는 엔진', permission_denied: '권한 부족' }[engine.state]);
}

export function EngineGate({ engine, engineLoading, engineError, openRuntimeSettings, children }: EngineProps & { children: ReactNode }) {
  if (engineLoading && !engine) return <StatePanel busy title={t("Docker Engine 연결 확인 중")} description={t("DockSlate 전용 엔진의 설치와 실행 상태를 확인하고 있습니다.")} />;
  if (engine?.state === 'connected') return <>{children}</>;
  if (engine?.state === 'busy') return <StatePanel busy title={t("런타임·디스크 작업 중")} description={t("작업을 마치면 연결 상태와 목록을 자동으로 다시 조회합니다.")} />;
  return <>{engineError && <ErrorNotice message={engineError} />}<StatePanel icon={engine?.state === 'permission_denied' ? 'warning' : 'containers'} title={engine?.state === 'permission_denied' ? t("Docker Engine 접근 권한이 없습니다") : engine?.state === 'unsupported' ? t("독립 엔진을 사용할 수 없습니다") : t("DockSlate 엔진이 실행되지 않았습니다")} description={(engine?.message ? t(engine.message) : null) ?? engineError ?? t("Settings에서 독립 엔진의 설치와 실행 상태를 확인하세요.")}>{openRuntimeSettings && <button className="button primary" onClick={openRuntimeSettings}>{t("엔진 설정")}</button>}</StatePanel></>;
}

export default function App() {
  const language = useLanguage();
  const [page, updatePage] = useState<Page>('Overview');
  const [showEngineSetup, setShowEngineSetup] = useState(false);
  const setupChecked = useRef(false);
  const [visited, setVisited] = useState(1);
  const setPage = useCallback((next: Page) => { setVisited(current => current | (1 << menu.findIndex(item => item.page === next))); updatePage(next); }, []);
  const [diskBusy, setDiskBusy] = useState(false);
  const [imageBuildBusy, setImageBuildBusy] = useState(false);
  const [imageRunBusy, setImageRunBusy] = useState(false);
  const [containerEditBusy, setContainerEditBusy] = useState(false);
  const [volumeBusy, setVolumeBusy] = useState(false);
  const [buildTransferBusy, setBuildTransferBusy] = useState(false);
  const [composeBusy, setComposeBusy] = useState(false);
  const build = useImageBuild(setImageBuildBusy, (visited & (1 << menu.findIndex(item => item.page === 'Builds'))) !== 0);
  const compose = useComposeImport({ onBusy: setComposeBusy, onDockerfileSelected: async selection => {
    if (!selection.contextPath || !selection.dockerfile) throw new Error('빌드 소스 파일을 확인하세요.');
    setPage('Builds');
    await build.start({ contextPath: selection.contextPath, dockerfile: selection.dockerfile, tag: `dockslate-import-${Date.now().toString(36)}:latest` });
  } });
  const [containerRequest, setContainerRequest] = useState<ContainerOpenRequest | null>(null);
  const [containerShow, setContainerShow] = useState<ContainerShowRequest | null>(null);
  const showContainer = useCallback((id: string, tab: ContainerShowRequest['tab']) => { setContainerShow({ id, tab, sequence: Date.now() }); setPage('Containers'); }, [setPage]);
  const [imagePullBusy, setImagePullBusy] = useState(false);
  const [wslTabRequest] = useState(() => pendingCompaction() !== null);
  const [dockerTabRequest, setDockerTabRequest] = useState(0);
  const [runtimeTabRequest, setRuntimeTabRequest] = useState(0);
  const [closeNotice, setCloseNotice] = useState<string | null>(null);
  const showSettings = useCallback(() => { setRuntimeTabRequest(value => value + 1); setPage('Settings'); }, [setPage]);
  const navigateOverview = useCallback((next: Page) => { if (next === 'Disk Manager') setDockerTabRequest(value => value + 1); setPage(next); }, [setPage]);
  const createContainer = useCallback((result: RunResult) => { setContainerRequest({ ...result, sequence: Date.now() }); setPage('Containers'); }, [setPage]);
  useEffect(() => { if (wslTabRequest) setPage('Disk Manager'); }, [wslTabRequest, setPage]);
  const engineQuery = useBackendQuery('engine_status');
  const installerQuery = useBackendQuery('installer_setup_mode', undefined, '__TAURI_INTERNALS__' in window);
  const installerMode = '__TAURI_INTERNALS__' in window ? installerQuery.data : false;
  const [finishingSetup, setFinishingSetup] = useState(false);
  const finishingSetupRequest = useRef(false);
  const [setupError, setSetupError] = useState<string | null>(null);
  const [startupError, setStartupError] = useState<string | null>(null);
  const startup = useStartupSettings();
  const runtime = useDockSlateRuntime(imagePullBusy || imageBuildBusy || imageRunBusy || containerEditBusy || volumeBusy || buildTransferBusy || composeBusy);
  useEffect(() => { if (installerMode) setShowEngineSetup(true); }, [installerMode]);
  const completeSetup = useCallback(async () => {
    if (!installerMode) { setShowEngineSetup(false); return; }
    if (finishingSetupRequest.current) return;
    finishingSetupRequest.current = true;
    setFinishingSetup(true); setSetupError(null);
    try { await backend('installer_setup_finish'); }
    catch (error) { setSetupError(errorMessage(error)); }
    finally { finishingSetupRequest.current = false; setFinishingSetup(false); }
  }, [installerMode]);
  useEffect(() => {
    if (setupChecked.current || !runtime.query.data || installerMode === null || startup.loading) return;
    if (installerMode) { setupChecked.current = true; return; }
    if (runtime.query.data.state === 'stopped' && startup.data?.autoStartAllowed && (startup.engineOnLaunch || startup.data.engineFromLogin) && !runtime.query.data.blockedReasons.length) {
      if (runtime.controlsDisabled) return;
      setupChecked.current = true;
      void runtime.startAutomatically().then(setStartupError).catch(error => setStartupError(errorMessage(error)));
    } else {
      setupChecked.current = true;
      if (['not_installed', 'unsupported'].includes(runtime.query.data.state)) setShowEngineSetup(true);
    }
  }, [runtime.query.data, runtime.controlsDisabled, installerMode, startup.loading, startup.data, startup.engineOnLaunch]);
  useEffect(() => {
    if (!('__TAURI_INTERNALS__' in window)) return;
    let disposed = false;
    let unsubscribe: (() => void) | undefined;
    void listen<string>('close-blocked', event => setCloseNotice(event.payload)).then(stop => {
      if (disposed) stop(); else unsubscribe = stop;
    }).catch(failure => setCloseNotice(`앱 상태 알림을 수신하지 못했습니다: ${errorMessage(failure)}`));
    return () => { disposed = true; unsubscribe?.(); };
  }, []);
  useEffect(() => {
    if (engineQuery.loading || engineQuery.data?.state !== 'busy') return;
    const timer = window.setTimeout(() => void engineQuery.poll(), 1000);
    return () => window.clearTimeout(timer);
  }, [engineQuery.loading, engineQuery.poll, engineQuery.data?.state]);
  const engine: EngineStatus | null = runtime.busy || diskBusy ? {
    ...engineQuery.data, state: 'busy', context: 'dockslate', endpoint: 'wsl://DockSlate/var/run/docker.sock',
    engine: engineQuery.data?.engine ?? null, serverVersion: engineQuery.data?.serverVersion ?? null,
    apiVersion: engineQuery.data?.apiVersion ?? null, ownerPath: engineQuery.data?.ownerPath ?? null,
    message: diskBusy ? t("디스크 작업이 끝날 때까지 엔진 연결을 기다립니다.") : t("런타임 작업이 끝나면 연결 상태를 자동으로 확인합니다."),
  } : engineQuery.data;
  const engineProps: EngineProps = { engine, engineLoading: engineQuery.loading, engineError: engine?.state === 'busy' ? null : engineQuery.error, reloadEngine: engineQuery.reload, openRuntimeSettings: showSettings, language, mutationBlocked: imageBuildBusy || imageRunBusy || containerEditBusy || volumeBusy || buildTransferBusy || composeBusy };
  const busy = diskBusy || containerEditBusy;
  const [tray, setTray] = useState({ hidden: false, pauseEvents: false });
  useEffect(() => {
    if (!('__TAURI_INTERNALS__' in window)) return;
    const subscription = listen<typeof tray>('tray-visibility', event => setTray(event.payload))
      .catch(error => setCloseNotice(errorMessage(error)));
    return () => { void subscription.then(stop => stop?.()); };
  }, []);
  const events = useDockerEvents(engine, !tray.pauseEvents && !runtime.busy && !diskBusy && !showEngineSetup);
  const trayRefreshDisabled = engineQuery.loading || runtime.busy || runtime.preparing || diskBusy || !!engineProps.mutationBlocked;
  useEffect(() => {
    if (!('__TAURI_INTERNALS__' in window)) return;
    let disposed = false;
    let unsubscribe: (() => void) | undefined;
    void listen<string>('tray-action', ({ payload }) => {
      if (payload === 'refresh') {
        if (!trayRefreshDisabled) void engineQuery.reload();
        return;
      }
      if (diskBusy || containerEditBusy) {
        setCloseNotice(t('선택한 작업이 진행 중입니다. 완료 후 다시 시도하세요.'));
        return;
      }
      setShowEngineSetup(false);
      if (payload === 'settings') setPage('Settings');
      else if (payload === 'containers') setPage('Containers');
      else if (payload === 'images') setPage('Images');
    }).then(stop => { if (disposed) stop(); else unsubscribe = stop; })
      .catch(error => setCloseNotice(errorMessage(error)));
    return () => { disposed = true; unsubscribe?.(); };
  }, [diskBusy, containerEditBusy, setPage, trayRefreshDisabled, engineQuery.reload]);
  useEffect(() => {
    if (!('__TAURI_INTERNALS__' in window)) return;
    void backend('desktop_tray_language', { language }).catch(error => setCloseNotice(errorMessage(error)));
  }, [language]);
  const tone = engine?.state === 'connected' ? 'success' : engine?.state === 'busy' ? 'accent' : engine?.state === 'permission_denied' ? 'danger' : 'warning';

  if (installerMode === null) return <main className="main-content"><StatePanel busy={!installerQuery.error} title={t('설치 상태를 확인하고 있습니다.')} />{installerQuery.error && <ErrorNotice message={installerQuery.error} onRetry={() => void installerQuery.reload()} />}</main>;
  if (showEngineSetup) return <Suspense fallback={<StatePanel busy title={t('Docker Engine 준비')} description={t('설치 상태를 확인하고 있습니다.')} />}><EngineSetup runtime={runtime} engine={engine} installerMode={installerMode} finishing={finishingSetup} finishError={setupError} onContinue={() => void completeSetup()} onSettings={() => { setShowEngineSetup(false); showSettings(); }} />{runtime.dialog}</Suspense>;

  return <div className="app-shell"><header className="app-topbar"><div className="app-brand"><span className="brand-mark"><svg viewBox="0 0 28 28" width="25" height="25" fill="none" aria-hidden="true"><path d="M5 5h11l7 7v11H12l-7-7z" stroke="currentColor" strokeWidth="2" /><path d="M5 16h11V5M16 16l7 7" stroke="currentColor" strokeWidth="2" /></svg></span>DockSlate</div><div className="engine-topline"><span className="topline-owner">DockSlate{engine?.engine ? ` · ${engine.engine}` : ''}</span><StatusBadge tone={tone}>{engineLabel(engine, engineQuery.loading)}</StatusBadge>{runtime.query.data?.state === 'stopped' && <button className="button" disabled={runtime.controlsDisabled} onClick={() => runtime.requestAction('start')}><Icon name="play" size={16}/>{t('엔진 시작')}</button>}<RefreshButton busy={engineQuery.loading || runtime.busy || runtime.preparing || diskBusy || !!engineProps.mutationBlocked} onClick={() => void engineQuery.reload()} /></div></header><aside className="sidebar"><nav aria-label={t("주요 메뉴")}>{menu.map(item => <div key={item.page}>{item.page === 'Settings' && <div className="nav-divider" />}<button className={`nav-item ${page === item.page ? 'active' : ''}`} disabled={busy} data-tooltip={busy ? t("작업이 진행 중입니다") : undefined} onClick={() => setPage(item.page)} aria-current={page === item.page ? 'page' : undefined}><Icon name={item.icon} />{t(item.page)}</button></div>)}</nav></aside><main className="main-content"><div className="page">{startupError && engine?.state !== 'connected' && <ErrorNotice message={startupError} onRetry={showSettings}/>} {events.error && <ErrorNotice message={t("Docker 변경 알림 연결이 끊어졌습니다. 다시 연결하고 있습니다.")} onRetry={events.reconnect} />}{imageBuildBusy && <div className="notice info" role="status"><Icon name="images" /><div><strong>{t("이미지 빌드 중")}</strong><p>{t("다른 메뉴를 확인하는 동안 빌드를 계속합니다.")}</p></div><button className="button small" onClick={() => setPage('Builds')}>{t("빌드 보기")}</button></div>}{closeNotice && <div className="notice warning-notice" role="alert"><Icon name="warning" /><div><strong>{t("앱 종료 상태")}</strong><p>{closeNotice}</p></div><button className="icon-button" onClick={() => setCloseNotice(null)} aria-label={t("종료 알림 닫기")} data-tooltip={t("종료 알림 닫기")}><Icon name="close" size={16} /></button></div>}<div data-page="Overview" hidden={page !== 'Overview'}>{(visited & (1 << menu.findIndex(item => item.page === 'Overview'))) !== 0 && <Suspense fallback={<p className="loading-line" role="status">{t('화면을 여는 중…')}</p>}><Overview {...engineProps} navigate={navigateOverview} onShowContainer={showContainer} /></Suspense>}</div><div className="list-page" data-page="Containers" hidden={page !== 'Containers'}>{(visited & (1 << menu.findIndex(item => item.page === 'Containers'))) !== 0 && <Suspense fallback={<p className="loading-line" role="status">{t('화면을 여는 중…')}</p>}><Containers {...engineProps} onEditBusy={setContainerEditBusy} active={page === 'Containers'} streamsPaused={tray.hidden} openRequest={containerRequest} showRequest={containerShow} /></Suspense>}</div><div className="list-page" data-page="Images" hidden={page !== 'Images'}>{(visited & (1 << menu.findIndex(item => item.page === 'Images'))) !== 0 && <Suspense fallback={<p className="loading-line" role="status">{t('화면을 여는 중…')}</p>}><Images {...engineProps} building={imageBuildBusy} onRunBusy={setImageRunBusy} onPullBusy={setImagePullBusy} onContainerCreated={createContainer} /></Suspense>}</div><div className="list-page" data-page="Resources" hidden={page !== 'Resources'}>{(visited & (1 << menu.findIndex(item => item.page === 'Resources'))) !== 0 && <Suspense fallback={<p className="loading-line" role="status">{t('화면을 여는 중…')}</p>}><Resources {...engineProps} onBusy={setVolumeBusy} /></Suspense>}</div><div className="list-page" data-page="Builds" hidden={page !== 'Builds'}>{(visited & (1 << menu.findIndex(item => item.page === 'Builds'))) !== 0 && <Suspense fallback={<p className="loading-line" role="status">{t('화면을 여는 중…')}</p>}><Builds {...engineProps} build={build} compose={compose} onBusy={setBuildTransferBusy} importBlocked={imageRunBusy || volumeBusy || buildTransferBusy || imageBuildBusy} /></Suspense>}</div><div className="list-page" data-page="Disk Manager" hidden={page !== 'Disk Manager'}>{(visited & (1 << menu.findIndex(item => item.page === 'Disk Manager'))) !== 0 && <Suspense fallback={<p className="loading-line" role="status">{t('화면을 여는 중…')}</p>}><DiskManager {...engineProps} runtime={runtime} dockerTabRequest={dockerTabRequest} openWsl={wslTabRequest} onDiskBusy={setDiskBusy} /></Suspense>}</div><div data-page="Settings" hidden={page !== 'Settings'}>{(visited & (1 << menu.findIndex(item => item.page === 'Settings'))) !== 0 && <Suspense fallback={<p className="loading-line" role="status">{t('화면을 여는 중…')}</p>}><Settings {...engineProps} runtime={runtime} runtimeRequest={runtimeTabRequest} startup={startup} /></Suspense>}</div></div></main>{runtime.dialog}</div>;
}
