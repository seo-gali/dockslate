import { useCallback,useEffect,useRef,useState } from 'react';
import { OperationNotice,type Operation } from './actions';
import { usePreviewCleanup } from './previewCleanup';
import { backend,refreshDashboardAfterMutation,useBackendQuery } from './api';
import { ConfirmDialog,ErrorNotice,Icon,StatePanel,StatusBadge,errorMessage } from './components';
import { getLocale,t } from "./i18n";
import type { RuntimeInstallPreview,RuntimeResult,RuntimeState } from './ipc/contracts/runtime';
export type { RuntimeInstallPreview,RuntimeState,RuntimeStatus } from './ipc/contracts/runtime';






type RuntimeAction = 'install' | 'start' | 'stop';

const stateLabels: Record<RuntimeState, string> = {
  not_installed: '미설치', stopped: '중지됨', running: '실행 중', installing: '설치 중',
  starting: '시작 중', stopping: '중지 중', failed: '실패', unsupported: '사용 불가',
};
const actionLabels: Record<RuntimeAction, string> = { install: '설치', start: '시작', stop: '중지' };
const isWorking = (state?: RuntimeState) => state === 'installing' || state === 'starting' || state === 'stopping';
const statusMessages: Partial<Record<RuntimeState, string>> = {
  not_installed: 'DockSlate 전용 런타임이 설치되지 않았습니다.',
  stopped: 'DockSlate 엔진이 중지되었습니다. 시작 버튼으로 다시 실행할 수 있습니다.',
  running: 'DockSlate 전용 배포판이 실행 중입니다. 엔진 연결 상태는 엔진 연결 정보 탭에서 확인해 주세요.',
  installing: 'DockSlate 전용 런타임을 설치하고 있습니다.',
  starting: 'DockSlate 전용 엔진을 시작하고 있습니다.',
  stopping: 'DockSlate 전용 엔진과 배포판을 중지하고 있습니다.',
};
const runtimeMessage = (state: RuntimeState) => { const message = statusMessages[state]; return message ? t(message) : undefined; };

export function useDockSlateRuntime(externalBusy = false) {
  const query = useBackendQuery('runtime_status');
  const [preparing, setPreparing] = useState(false);
  const [resetting, setResetting] = useState(false);
  const [pending, setPending] = useState<RuntimeAction | null>(null);
  const [tracking, setTracking] = useState<RuntimeAction | null>(null);
  const [confirmation, setConfirmation] = useState<RuntimeAction | null>(null);
  const [preview, setPreview] = useState<RuntimeInstallPreview | null>(null);
  usePreviewCleanup('runtime', preview?.token);
  const [acknowledged, setAcknowledged] = useState(false);
  const [dialogError, setDialogError] = useState<string | null>(null);
  const [operation, setOperation] = useState<Operation>(null);
  const requestInFlight = useRef(false);
  const previousState = useRef<RuntimeState | undefined>(undefined);
  const previousRevision = useRef(query.revision);
  const busy = resetting || pending !== null || tracking !== null || isWorking(query.data?.state);
  const controlsDisabled = externalBusy || busy || preparing || query.loading || !query.data || confirmation !== null;

  useEffect(() => {
    const state = query.data?.state;
    if (!state) return;
    if (isWorking(previousState.current) && !isWorking(state) && previousRevision.current === query.revision) void refreshDashboardAfterMutation();
    previousState.current = state;
    previousRevision.current = query.revision;
  }, [query.data?.state, query.revision]);
  useEffect(() => {
    if (query.loading || !busy || resetting) return;
    const timer = window.setTimeout(() => void query.poll(), 1000);
    return () => window.clearTimeout(timer);
  }, [busy, resetting, query.loading, query.poll]);
  useEffect(() => {
    if (!tracking || pending || query.loading || !query.data || isWorking(query.data.state)) return;
    const failed = query.data.state === 'failed' || query.data.state === 'unsupported' || query.data.state === 'not_installed' || query.data.operation?.state === 'failed';
    setOperation(failed ? { tone: 'danger', message: query.data.operation?.message ?? query.data.message } : null);
    setTracking(null);
  }, [tracking, pending, query.loading, query.data]);

  const loadInstallPreview = useCallback(async () => {
    setPreparing(true);
    setPreview(null);
    setDialogError(null);
    setOperation({ tone: 'accent', message: t("설치 대상과 필요한 환경을 확인하고 있습니다…") });
    try {
      const value = await backend('runtime_install_preview');
      setPreview(value);
      setAcknowledged(false);
      if (value.eligible && value.token) {
        setConfirmation('install');
        setOperation(null);
      } else {
        setOperation({ tone: 'danger', message: t("설치 조건을 충족하지 못했습니다. 아래 차단 사유를 확인하세요.") });
      }
    } catch (failure) {
      setOperation({ tone: 'danger', message: t("설치 조건 확인 실패: {p1}", { p1: errorMessage(failure) }) });
    } finally {
      setPreparing(false);
    }
  }, []);

  const prepareInstall = useCallback(async () => {
    if (requestInFlight.current || controlsDisabled || (query.data?.state !== 'not_installed' && !query.data?.retryableInstallation)) return;
    requestInFlight.current = true;
    try { await loadInstallPreview(); }
    finally { requestInFlight.current = false; }
  }, [controlsDisabled, query.data?.state, query.data?.retryableInstallation, loadInstallPreview]);

  const prepareReinstall = useCallback(async () => {
    if (requestInFlight.current || controlsDisabled || !['failed', 'unsupported'].includes(query.data?.state ?? '')) return;
    requestInFlight.current = true;
    setResetting(true);
    setPreview(null);
    setOperation({ tone: 'accent', message: t('전용 엔진의 초기화 대상을 확인합니다. 별도 확인창에서 데이터 삭제를 승인하세요.') });
    try {
      const result = await backend('runtime_reinstall', { approved: true, korean: getLocale() === 'ko-KR' });
      setOperation(null);
      if (!result.cancelled) {
        await query.reload();
        await loadInstallPreview();
      }
    } catch (failure) {
      setOperation({ tone: 'danger', message: t('엔진 초기화 실패: {p1}', { p1: errorMessage(failure) }) });
    } finally {
      try { await refreshDashboardAfterMutation(); }
      finally { setResetting(false); requestInFlight.current = false; }
    }
  }, [controlsDisabled, query.data?.state, query.reload, loadInstallPreview]);

  const requestAction = useCallback((action: 'start' | 'stop') => {
    if (requestInFlight.current || controlsDisabled || query.data?.blockedReasons.length) return;
    if (query.data?.state !== (action === 'start' ? 'stopped' : 'running')) return;
    setConfirmation(action);
    setAcknowledged(false);
    setDialogError(null);
  }, [controlsDisabled, query.data]);

  const cancel = () => {
    if (pending) return;
    if (confirmation === 'install') setPreview(null);
    setConfirmation(null);
    setAcknowledged(false);
    setDialogError(null);
  };

  const execute = async () => {
    if (!confirmation || !acknowledged || busy || requestInFlight.current) return;
    if (confirmation === 'install' && (!preview?.eligible || !preview.token)) return;
    if (confirmation === 'install' && preview?.expiresAt != null && preview.expiresAt <= Date.now()) {
      setDialogError(t("설치 확인 정보가 만료되었습니다. 취소한 뒤 설치 조건을 다시 확인하세요."));
      setAcknowledged(false);
      return;
    }
    await perform(confirmation);
  };

  const perform = async (action: RuntimeAction): Promise<string | null> => {
    requestInFlight.current = true;
    setPending(action);
    setDialogError(null);
    setOperation({ tone: 'accent', message: t("DockSlate 런타임 {p1} 요청을 처리하고 있습니다…", { p1: t(actionLabels[action]) }) });
    try {
      const token = preview?.token;
      let result: RuntimeResult;
      if (action === 'install') {
        if (!token) throw new Error(t("설치 확인 정보가 만료되었습니다. 취소한 뒤 설치 조건을 다시 확인하세요."));
        result = await backend('runtime_install', { token, approved: true, startEngine: true });
      } else result = await backend(action === 'start' ? 'runtime_start' : 'runtime_stop', { approved: true });
      const failed = result.state === 'failed' || result.state === 'unsupported' || result.state === 'not_installed';
      setOperation(failed ? { tone: 'danger', message: result.message } : isWorking(result.state) ? { tone: 'accent', message: runtimeMessage(result.state) ?? t("DockSlate 런타임 {p1} 중입니다.", { p1: t(actionLabels[action]) }) } : null);
      setTracking(isWorking(result.state) ? action : null);
      setConfirmation(null);
      setAcknowledged(false);
      setPreview(null);
      return failed ? result.message : null;
    } catch (failure) {
      const message = t("{p1} 실패: {p2}", { p1: t(actionLabels[action]), p2: errorMessage(failure) });
      setDialogError(message);
      setOperation({ tone: 'danger', message });
      setAcknowledged(false);
      return message;
    } finally {
      try { await refreshDashboardAfterMutation(); }
      finally { setPending(null); requestInFlight.current = false; }
    }
  };
  const startAutomatically = async () => {
    if (controlsDisabled || requestInFlight.current || query.data?.state !== 'stopped' || query.data.blockedReasons.length) return null;
    return perform('start');
  };

  const dialog = confirmation && <ConfirmDialog
    title={confirmation === 'install' ? t("Docker Engine 설치 및 시작") : t("DockSlate 런타임 {p1} 확인", { p1: t(actionLabels[confirmation]) })}
    label={confirmation === 'install' ? t("설치 및 시작 승인") : t("{p1} 승인 및 실행", { p1: t(actionLabels[confirmation]) })}
    busy={pending !== null}
    error={dialogError}
    acknowledged={acknowledged}
    onAcknowledge={setAcknowledged}
    onCancel={cancel}
    onConfirm={() => void execute()}
  >
    {confirmation === 'install' && preview ? <>
      <p>{preview.retryableInstallation ? t("가져오기 전에 실패한 다운로드를 다시 시도합니다. 대상과 영향을 확인하고 새로 승인하세요.") : t("다음 대상을 새로 설치합니다.")}</p>
      <ul className="dialog-target-list">{preview.targets.map((target, index) => <li key={index}>{target}</li>)}</ul>
      <p>{t("새 엔진은 모든 IPv4 주소에 게시한 TCP 포트를 기본으로 Windows LAN에 전달합니다. 실제 접속은 방화벽 설정에 따라 달라집니다. 설정 → Windows 포트에서 끌 수 있습니다.")}</p>
      {preview.impact.map((impact, index) => <p key={index}>{impact}</p>)}
      <p><strong>{t("설치가 끝나면 새 Docker Engine을 시작하고 연결을 확인합니다.")}</strong></p>
      <p><strong>{t("필요한 환경")}</strong></p>
      <ul className="dialog-target-list">{preview.requirements.map((requirement, index) => <li key={index}>{requirement}</li>)}</ul>
      <p>{t("DockSlate 전용 WSL 배포판과 저장소에서 컨테이너·이미지·볼륨을 관리합니다. 기존 Docker 데이터는 자동으로 가져오지 않습니다.")}</p>
      {preview.expiresAt != null && <p>{t("승인 정보 만료:") + " "}{new Date(preview.expiresAt).toLocaleTimeString(getLocale())}</p>}
    </> : confirmation === 'start' ? <>
      <ul className="dialog-target-list"><li>{query.data?.distribution}{" " + t("· Moby 엔진")}</li></ul>
      <p>{t("DockSlate 배포판과 컨테이너 엔진을 시작합니다. 저장된 컨테이너는 재시작 정책에 따라 자동으로 실행될 수 있습니다.")}</p>
    </> : <>
      <ul className="dialog-target-list"><li>{query.data?.distribution}{" " + t("· Moby 엔진 · 이 엔진의 실행 중 컨테이너")}</li></ul>
      <p className="danger">{t("실행 중인 컨테이너와 컨테이너에 연결된 서비스가 중단됩니다. 저장하지 않은 메모리 상태와 연결은 복구되지 않습니다.")}</p>
      <p>{t("DockSlate 배포판을 중지합니다. 저장된 컨테이너·이미지·볼륨은 유지되며 다음 시작 시 다시 사용할 수 있습니다.")}</p>
    </>}
  </ConfirmDialog>;

  return ({ query, preparing, busy, controlsDisabled, preview, operation, setOperation, prepareInstall, prepareReinstall, requestAction, startAutomatically, dialog });
}

export function RuntimePanel({ runtime }: { runtime: ReturnType<typeof useDockSlateRuntime> }) {
  const { query, preview } = runtime;
  const status = query.data;
  const operationTime = status?.operation?.completedAt ?? status?.operation?.updatedAt ?? status?.operation?.startedAt;
  const operationDate = operationTime == null ? null : new Date(operationTime);
  const blockers = preview && !preview.eligible && (status?.state === 'not_installed' || status?.retryableInstallation) ? preview.blockedReasons : status?.blockedReasons ?? [];
  return <section className="settings-panel" style={{ marginBottom: 16 }} aria-busy={runtime.busy || runtime.preparing}>
    <h2>{t("DockSlate 런타임")}</h2>
    <div className="settings-help">
      <OperationNotice operation={runtime.operation} onDismiss={() => runtime.setOperation(null)} />
      {query.error && <ErrorNotice message={query.error} onRetry={() => void query.reload()} />}
      {query.loading && !status ? <StatePanel busy icon="settings" title={t("런타임 상태 확인 중")} description={t("DockSlate 배포판과 엔진의 현재 상태를 조회합니다.")} /> : status && <>
        <dl className="settings-properties" style={{ padding: 0 }}>
          <dt>{t("런타임 상태")}</dt><dd><StatusBadge tone={status.state === 'running' ? 'success' : status.state === 'failed' ? 'danger' : isWorking(status.state) ? 'accent' : status.state === 'stopped' ? 'muted' : 'warning'}>{t(stateLabels[status.state])}</StatusBadge>{query.loading && <span className="muted" style={{ marginLeft: 12 }}>{t("상태 갱신 중…")}</span>}</dd>
          <dt>{t("WSL 배포판")}</dt><dd>{status.distribution}</dd>
          <dt>{t("설치 위치")}</dt><dd className="mono">{status.installPath ?? (status.state === 'not_installed' ? t("설치 전") : t("미확인"))}</dd>
          <dt>{t("상태 안내")}</dt><dd>{runtimeMessage(status.state) ?? status.message}</dd>
          {status.operation && isWorking(status.state) && <><dt>{t("최근 작업")}</dt><dd>{status.operation.message}</dd></>}
        </dl>
        {status.operation?.state === 'failed' && <details className="runtime-diagnostics"><summary>{t("이전 작업 실패")}{operationDate && Number.isFinite(operationDate.getTime()) && <> · <time dateTime={operationDate.toISOString()}>{operationDate.toLocaleString(getLocale())}</time></>}</summary><p>{status.operation.message}</p></details>}
        {statusMessages[status.state] && <details className="runtime-diagnostics"><summary>{t("원본 런타임 진단")}</summary><p>{status.message}</p>{status.operation && status.operation.state !== 'failed' && <p>{status.operation.message}</p>}</details>}
        {blockers.length > 0 && <div><p><strong>{t("작업 차단 사유")}</strong></p><ul className="disk-blockers" style={{ marginTop: 8 }}>{blockers.map((reason, index) => <li key={index}><Icon name="warning" size={14} /><span>{reason}</span></li>)}</ul></div>}
        <div className="detail-actions" style={{ marginTop: 0 }}>
          {(status.state === 'not_installed' || status.retryableInstallation) && <button className="button primary" disabled={runtime.controlsDisabled} onClick={() => void runtime.prepareInstall()}><Icon name="download" size={16} />{runtime.preparing ? t("설치 조건 확인 중…") : status.retryableInstallation ? t("다운로드 다시 시도…") : t("Docker Engine 설치…")}</button>}
          {status.state === 'stopped' && <button className="button primary" disabled={runtime.controlsDisabled || blockers.length > 0} onClick={() => runtime.requestAction('start')}><Icon name="play" size={16} />{t("런타임 시작…")}</button>}
          {status.state === 'running' && <button className="button" disabled={runtime.controlsDisabled || blockers.length > 0} onClick={() => runtime.requestAction('stop')}><Icon name="stop" size={16} />{t("런타임 중지…")}</button>}
          {(status.state === 'unsupported' || (status.state === 'failed' && !status.retryableInstallation)) && <button className="button" disabled={runtime.controlsDisabled} onClick={() => void runtime.prepareReinstall()}><Icon name="download" size={16} />{t('엔진 초기화 후 다시 설치…')}</button>}
          {isWorking(status.state) && <span className="muted" role="status">{t(stateLabels[status.state])}{t("… 완료 상태를 확인하고 있습니다.")}</span>}
          {status.retryableInstallation && <span className="muted">{t("다운로드 실패 원인을 해결한 뒤 새로 승인하여 다시 시도할 수 있습니다.")}</span>}
          {(status.state === 'unsupported' || (status.state === 'failed' && !status.retryableInstallation)) && <span className="muted">{t('초기화하면 전용 엔진의 컨테이너·이미지·볼륨이 삭제됩니다. 삭제할 경로는 확인창에 표시됩니다.')}</span>}
          {(status.state === 'running' || status.state === 'stopped') && <span className="muted" style={{ fontSize: '0.923077rem' }}>{status.state === 'running' ? t("중지하면 이 엔진의 컨테이너와 서비스가 중단됩니다. 저장된 데이터는 유지됩니다.") : t("저장된 컨테이너·이미지·볼륨은 다음 시작 시 다시 사용할 수 있습니다.")}</span>}
        </div>
      </>}
      {runtime.busy && query.error && <p role="status">{t("작업 결과를 확인하지 못했습니다. 다시 조회하여 실제 완료 상태를 확인하세요.")}</p>}
    </div>
  </section>;
}
