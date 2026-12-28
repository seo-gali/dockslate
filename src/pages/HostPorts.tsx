import { useEffect, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { ConfirmDialog, ErrorNotice, StatusBadge, errorMessage } from '../components';
import { t } from '../i18n';
import { backend } from '../ipc/client';
import { useBackendQuery } from '../api';
import { portAddress, unpublishedPorts } from '../containerPorts';
import type { HostPortException, HostPortsStatus } from '../ipc/contracts/runtime';

const portStates = {
  local: 'localhost 전용', mirrored: 'WSL 직접 경로 · LAN 확인 필요', unsupported: 'Windows 중계 미지원',
  unverified: 'WSL 경로 확인 필요', guestOnly: 'WSL의 지정 주소에만 게시됨', noInterface: 'Windows LAN 주소 없음',
  candidate: '전달 가능', notAllowed: '이 PC에서만 접속', excluded: 'NAT 중계 제외', directRequired: '원본 IP가 필요한 포트 · NAT 중계 중지',
} as const;
const bindingStates = {
  forwarding: 'Windows에서 수신 중', off: '전달 꺼짐', conflict: '다른 프로세스가 수신 중',
  bindConflict: '포트 점유 또는 예약', bindFailed: '포트를 열 수 없음', ambiguous: '게시 포트 중복', limit: '전달 포트 한도 도달',
} as const;
const firewallStates = {
  unknown: '방화벽 상태 미확인', disabled: '이 네트워크의 방화벽 꺼짐', policyBlock: '인바운드 정책에서 차단',
  ruleActive: 'DockSlate 허용 규칙 적용됨', ruleInactive: '로컬 허용 규칙 미적용',
  defaultBlock: '기본 인바운드 차단 · 허용 규칙 확인 필요', defaultAllow: '기본 인바운드 허용',
  ruleConflict: '방화벽 규칙 충돌', ruleBlocked: '인바운드 차단 규칙 있음',
  externalAllow: '인바운드 허용 규칙 적용됨', ruleScoped: '범위가 제한된 방화벽 규칙 있음',
} as const;
const exceptionLabels = { allow: '다른 기기 허용', exclude: 'NAT 중계에서 제외', requireOriginalIp: '원본 클라이언트 IP 필요' } as const;
type Port = HostPortsStatus['ports'][number];
type Binding = Port['bindings'][number];
const portReasons: Partial<Record<Port['state'], string>> = {
  local: '이 PC에서만 접속하도록 설정된 포트입니다. 다른 기기에서 접속하려면 컨테이너 수정에서 호스트 IP를 0.0.0.0으로 바꾼 뒤 허용해 주세요.',
  mirrored: 'WSL이 네트워크에 직접 연결되어 있습니다. 다른 기기에서 접속되지 않으면 Windows 방화벽을 확인해 주세요.',
  unsupported: '이 형식의 포트는 다른 기기로 전달할 수 없습니다.',
  unverified: 'WSL 연결을 확인하지 못했습니다. 새로고침해 주세요.',
  guestOnly: 'WSL 안의 주소에만 연결된 포트입니다. 컨테이너 수정에서 호스트 IP를 0.0.0.0으로 바꿔 주세요.',
  noInterface: '이 PC가 네트워크에 연결되어 있지 않습니다. 연결 상태를 확인해 주세요.',
  notAllowed: '이 PC에서만 접속할 수 있습니다.',
  excluded: '고급 설정에서 다른 기기 접속을 막은 포트입니다.',
  directRequired: '고급 설정에서 원본 IP가 필요한 포트로 지정해 전달하지 않습니다.',
};
function remoteState(binding: Binding): { label: string; tone: 'success' | 'warning' | 'muted'; reason?: string } {
  if (binding.state === 'off') return { label: '꺼짐', tone: 'muted' };
  if (binding.state === 'conflict' || binding.state === 'bindConflict') return { label: '포트 충돌', tone: 'warning', reason: '다른 프로그램이 같은 포트를 사용하고 있습니다. 해당 프로그램을 종료하거나 컨테이너 포트를 바꿔 주세요.' };
  if (binding.state === 'ambiguous') return { label: '포트 충돌', tone: 'warning', reason: '여러 컨테이너가 같은 포트를 사용합니다. 한쪽 포트를 바꿔 주세요.' };
  if (binding.state === 'bindFailed') return { label: '연결 실패', tone: 'warning', reason: '포트를 열지 못했습니다. 새로고침한 뒤 다시 시도해 주세요.' };
  if (binding.state === 'limit') return { label: '한도 초과', tone: 'warning', reason: '한 번에 전달할 수 있는 포트 수를 넘었습니다.' };
  if (['ruleBlocked', 'ruleConflict', 'policyBlock'].includes(binding.firewall)) return { label: '방화벽 차단', tone: 'warning', reason: 'Windows 방화벽에 접속을 막는 규칙이 있습니다. 고급 설정에서 차단 규칙을 확인해 주세요.' };
  if (['defaultBlock', 'ruleInactive', 'ruleScoped'].includes(binding.firewall)) return { label: '방화벽 허용 필요', tone: 'warning', reason: 'Windows 방화벽에서 이 포트를 허용해야 접속할 수 있습니다.' };
  if (binding.firewall === 'unknown') return { label: '방화벽 확인 필요', tone: 'muted' };
  return { label: '접속 가능', tone: 'success' };
}

type Action = { type: 'enable'; enabled: boolean } | { type: 'admin' } |
  { type: 'exception'; port: number; exception: HostPortException | null } |
  { type: 'firewall'; address: string; port: number; allow: boolean };

export function HostPortsPanel() {
  const [status, setStatus] = useState<HostPortsStatus | null>(null);
  const [refreshing, setRefreshing] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [action, setAction] = useState<Action | null>(null);
  const [approved, setApproved] = useState(false);
  const [busy, setBusy] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [exceptionPort, setExceptionPort] = useState('');
  const [exceptionMode, setExceptionMode] = useState<HostPortException>('exclude');
  const containers = useBackendQuery('containers_list');
  const portNumber = Number(exceptionPort);
  const validPort = /^\d{1,5}$/.test(exceptionPort) && portNumber > 0 && portNumber <= 65535;
  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    function receive(refresh: boolean) {
      void backend('host_ports_status', { refresh }).then(value => {
        if (active) { setStatus(value); setRefreshing(refresh); setError(null); }
      }).catch(failure => {
        if (active) { setError(errorMessage(failure)); setRefreshing(false); }
      });
    }
    void listen('host-ports-changed', () => receive(false)).then(dispose => {
      if (active) { unlisten = dispose; receive(true); }
      else dispose();
    }).catch(failure => {
      if (active) { setError(errorMessage(failure)); setRefreshing(false); }
    });
    return () => { active = false; unlisten?.(); };
  }, []);

  useEffect(() => {
    if (!refreshing) return;
    const timer = window.setInterval(() => {
      void backend('host_ports_status', { refresh: false }).then(value => { setStatus(value); if (value.checked) setRefreshing(false); }).catch(() => {});
    }, 5000);
    return () => window.clearInterval(timer);
  }, [refreshing]);

  async function refresh() {
    setError(null);
    setRefreshing(true);
    try { setStatus(await backend('host_ports_status', { refresh: true })); }
    catch (failure) { setError(errorMessage(failure)); setRefreshing(false); }
  }
  function propose(value: Action) {
    setApproved(false);
    setActionError(null);
    setAction(value);
  }
  async function apply() {
    if (!approved || !action || busy) return;
    setBusy(true);
    setActionError(null);
    try {
      if (action.type === 'enable') {
        setStatus(await backend('host_ports_set', { enabled: action.enabled, approved }));
      } else if (action.type === 'exception') {
        const { port, exception } = action;
        setStatus(await backend('host_ports_set_exception', { port, exception, approved }));
        setExceptionPort('');
      } else if (action.type === 'firewall') {
        const { address, port, allow } = action;
        await backend('host_ports_firewall', { address, port, allow, approved });
      } else {
        await backend('desktop_restart_elevated', { approved });
      }
      setAction(null);
    } catch (failure) { setActionError(errorMessage(failure)); }
    finally { setBusy(false); }
  }
  const actionLabel = action?.type === 'enable' ? (action.enabled ? '다른 기기 접속 켜기' : '다른 기기 접속 끄기')
    : action?.type === 'admin' ? '관리자 권한으로 다시 열기'
    : action?.type === 'exception' ? (action.exception === 'allow' ? '다른 기기 허용' : action.exception ? '포트 예외 저장' : status?.exceptions.some(item => item.port === action.port && item.mode === 'allow') ? '허용 해제' : '포트 예외 제거')
    : action?.allow ? '방화벽에서 허용' : '허용 규칙 제거';
  const mode = status?.mode === 'nat' ? 'NAT' : status?.mode === 'mirrored' ? 'Mirrored' : status?.mode;
  const canAllow = (port: Port, binding: Binding) => !!status && status.elevated && binding.state === 'forwarding' &&
    !status.firewallFailed && !status.firewallChecking && ['defaultBlock', 'ruleScoped', 'ruleInactive', 'unknown'].includes(binding.firewall) &&
    !status.rules.some(rule => rule.address === binding.address && rule.port === port.port);
  const running = (containers.data ?? []).filter(container => container.state === 'running');
  const rows = running.flatMap(container => (container.publishedPorts ?? []).filter(port => port.ip !== '::' && port.ip !== '::1').map(port => ({
    container, port, scan: status?.ports.find(value => value.containerId === container.id && value.port === port.publicPort && value.containerPort === port.privatePort && value.protocol === port.protocol),
  })));
  const internal = running.flatMap(container => unpublishedPorts(container).map(port => ({ container, port })));
  const needsAdmin = !!status?.checked && !status.elevated && status.ports.some(port => port.bindings.some(binding => binding.state === 'forwarding' && ['방화벽 허용 필요', '방화벽 확인 필요'].includes(remoteState(binding).label)));
  return <section className="settings-panel appearance-panel" aria-label={t('Windows 포트')}>
    <h2>{t('Windows 포트')}</h2>
    <div className="appearance-row">
      <div><strong>{t('다른 기기에서 접속')}</strong>
        <p className="muted">{t('켜면 아래에서 허용한 포트에 같은 네트워크의 다른 기기가 접속할 수 있습니다.')}</p>
      </div>
      <button type="button" role="switch" className="switch" aria-label={t('다른 기기에서 접속')} aria-checked={!!status?.enabled} disabled={!status} onClick={() => status && propose({ type: 'enable', enabled: !status.enabled })}><span /></button>
    </div>
    <div className="host-port-body">
      <div className="section-heading"><h3>{t('실행 중인 컨테이너의 포트')}</h3><div className="toolbar">{refreshing && <span className="muted" role="status">{t('다른 기기 접속 상태 확인 중…')}</span>}{needsAdmin && <button className="button small" onClick={() => propose({ type: 'admin' })}>{t('방화벽 설정을 위해 관리자 권한으로 열기')}</button>}<button className="button small" disabled={refreshing} onClick={() => { void containers.reload(); void refresh(); }}>{t('포트 새로고침')}</button></div></div>
      {error && <ErrorNotice message={error} onRetry={() => void refresh()} />}
      {status?.preferenceError && <ErrorNotice message={t(status.preferenceError)} onRetry={() => void refresh()} />}
      {status?.firewallFailed && <ErrorNotice message={t("방화벽 조회에 실패했습니다. 표시된 규칙은 마지막 확인 결과입니다.")} onRetry={() => void refresh()} />}
      {status?.connectionLimitReached && <p role="alert">{t("중계 연결이 128개에 도달해 새 연결을 거부했습니다.")}</p>}
      {status?.error && <p className="muted">{t(status.error)}</p>}
      {rows.length > 0 ? <div className="table-wrap"><table className="data-table host-port-table" aria-label={t('실행 중인 컨테이너의 포트')}><thead><tr><th>{t('컨테이너')}</th><th>{t('이 PC 주소')}</th><th>{t('다른 기기에서 쓸 주소')}</th></tr></thead><tbody>{rows.map(({ container, port, scan }) => <tr key={`${container.id}/${port.ip}/${port.publicPort}/${port.protocol}`}>
        <td><strong>{container.name}</strong><span className="cell-subtext">{t('컨테이너 포트')} {port.privatePort}/{port.protocol}</span></td>
        <td className="mono">{portAddress(port)}</td>
        <td>{scan && status?.enabled && (scan.state === 'candidate' || scan.state === 'notAllowed') && <button className="button small" onClick={() => propose({ type: 'exception', port: port.publicPort, exception: scan.state === 'notAllowed' ? 'allow' : null })}>{t(scan.state === 'notAllowed' ? '다른 기기 허용' : '허용 해제')}</button>}{port.ip.startsWith('127.') ? <><span>{t('이 PC 전용')}</span><p className="usage-note">{t(portReasons.local!)}</p></> : scan?.bindings.length ? scan.bindings.map(binding => {
          const state = remoteState(binding);
          return <div className="host-port-remote" key={binding.address}><span className="mono">{binding.address}:{port.publicPort}</span><StatusBadge tone={state.tone}>{t(state.label)}</StatusBadge>{canAllow(scan, binding) && <button className="button small" onClick={() => propose({ type: 'firewall', address: binding.address, port: port.publicPort, allow: true })}>{t('방화벽에서 허용')}</button>}{state.reason && <p className="usage-note">{t(state.reason)}</p>}</div>;
        }) : scan && portReasons[scan.state] && (status?.enabled || scan.state !== 'notAllowed') ? <p className="usage-note">{t(portReasons[scan.state]!)}</p> : <span className="muted">{refreshing ? t('확인 중…') : status?.enabled ? t('확인하지 못했습니다. 포트를 새로고침해 주세요.') : t('꺼짐')}</span>}</td>
      </tr>)}</tbody></table></div> : containers.data && <p className="muted">{t('내 PC에 연결된 포트가 없습니다. 이미지를 실행할 때 포트를 추가하면 여기에 표시됩니다.')}</p>}
      {internal.length > 0 && <p className="usage-note">{t('컨테이너끼리만 접속할 수 있는 포트: {ports}', { ports: internal.map(({ container, port }) => `${container.name} ${port}`).join(', ') })}</p>}
    </div>
    <details className="host-port-group host-port-advanced">
      <summary className="host-port-note">{t('고급 설정')}</summary>
      {mode && mode !== 'unknown' && <div className="appearance-row"><span>{t('WSL 네트워크')}</span><strong>{mode}</strong></div>}
      <p className="host-port-note muted">{t('NAT 모드에서는 다른 기기의 IP 주소가 컨테이너에 전달되지 않습니다. IP별 접속 제한을 쓰는 포트는 원본 클라이언트 IP 필요로 지정해 주세요.')}</p>
      {status?.ports.map(port => <section className="host-port-group" key={JSON.stringify([port.containerId, port.guestAddress, port.port, port.protocol, port.containerPort])}>
        <div className="appearance-row"><span><strong>{port.container}</strong> · <span className="mono">{port.guestAddress}:{port.port} → {port.containerPort}/{port.protocol}</span></span>
          {port.state !== 'candidate' && <StatusBadge tone="muted">{t(portStates[port.state])}</StatusBadge>}
        </div>
        {port.loopbackListening && <p className="muted host-port-note">{t('Windows localhost 수신 확인됨')}</p>}
        {port.bindings.map(binding => {
          const blocked = binding.firewall === 'ruleConflict' || binding.firewall === 'ruleBlocked' || binding.firewall === 'policyBlock';
          return <div key={binding.address}>
            <div className="appearance-row">
              <div><strong className="mono">{binding.address}:{port.port}</strong> · {binding.interface}
                {binding.firewallProfile && <p className="muted">{t('활성 네트워크 프로필')} · {t(binding.firewallProfile)}</p>}
                <StatusBadge tone={blocked ? 'warning' : 'muted'}>{t(status.firewallChecking && binding.firewall === 'unknown'
                  ? '방화벽 규칙 확인 중…' : firewallStates[binding.firewall])}</StatusBadge>
              </div>
              <div className="toolbar">
                <StatusBadge tone={binding.state === 'forwarding' ? 'success' : binding.state === 'off' ? 'muted' : 'warning'}>
                  {t(bindingStates[binding.state])}{binding.pid ? ` · PID ${binding.pid}` : ''}
                </StatusBadge>
                
              </div>
            </div>
            {!!binding.firewallRules.length && <details className="host-port-note host-port-firewall">
              <summary>{t('적용 범위와 규칙 보기')}</summary>
              {blocked && <p className="muted">{t('Windows의 일반 인바운드 차단 규칙은 허용 규칙보다 우선합니다. Windows Defender 방화벽 고급 설정(wf.msc)의 인바운드 규칙에서 아래 이름과 범위를 확인하세요. 조직 정책으로 적용된 규칙은 관리자에게 문의하세요.')}</p>}
              <ul>{binding.firewallRules.map(({ rule, conditional }, index) => <li key={`${rule.source}/${rule.name}/${index}`}>
                <strong>{rule.displayName || rule.name}</strong> · {t(rule.action === 'Block' ? '차단' : '허용')}
                {conditional && <> · {t('접속 조건에 따라 적용')}</>}
                {rule.authenticatedBypass && <> · {t('인증된 연결의 차단 예외')}</>}
                <div className="muted">{rule.name} · {rule.source} · {rule.profiles.map(profile => t(profile)).join(', ')}</div>
                <div className="mono">{rule.program || t('모든 프로그램')} · {t(rule.protocol || 'Any')}</div>
                <div className="muted">{t('로컬 주소·포트')} · {rule.localAddresses.join(', ') || t('Any')} · {rule.localPorts.join(', ') || t('Any')}</div>
                <div className="muted">{t('원격 주소·포트')} · {rule.remoteAddresses.join(', ') || t('Any')} · {rule.remotePorts.join(', ') || t('Any')}</div>
                {!!rule.interfaceAliases.length && <div className="muted">{t('인터페이스')} · {rule.interfaceAliases.join(', ')}</div>}
              </li>)}</ul>
            </details>}
          </div>;
        })}
      </section>)}
      {!!status?.rules.length && <details className="host-port-group">
        <summary className="host-port-note">{t('DockSlate 방화벽 허용 규칙')}</summary>
        {status.rules.map(rule => <div className="appearance-row" key={`${rule.address}:${rule.port}`}>
          <span className="mono">{rule.address}:{rule.port} · TCP</span>
          {status.elevated && <button className="button small" onClick={() => propose({ type: 'firewall', address: rule.address, port: rule.port, allow: false })}>{t('허용 규칙 제거')}</button>}
        </div>)}
      </details>}
      <details className="host-port-group">
        <summary className="host-port-note">{t('포트 예외 관리')}</summary>
        <p className="host-port-note muted">{t('예외는 TCP 호스트 포트에 저장되며 컨테이너를 재생성해도 유지됩니다. WSL의 직접 연결은 WSL과 방화벽 정책을 따릅니다.')}</p>
        <form className="appearance-row" onSubmit={event => {
          event.preventDefault();
          if (validPort) propose({ type: 'exception', port: portNumber, exception: exceptionMode });
        }}>
          <div className="toolbar">
            <label htmlFor="host-port-exception">{t('TCP 호스트 포트')}</label>
            <input id="host-port-exception" className="text-input" type="number" value={exceptionPort} onChange={event => setExceptionPort(event.target.value)} min={1} max={65535} />
            <select className="text-input" aria-label={t('포트 예외 유형')} value={exceptionMode} onChange={event => setExceptionMode(event.target.value as HostPortException)}>
              <option value="exclude">{t(exceptionLabels.exclude)}</option>
              <option value="requireOriginalIp">{t(exceptionLabels.requireOriginalIp)}</option>
            </select>
          </div>
          <button className="button small" disabled={!validPort || !status || !!status.preferenceError}>{t('포트 예외 저장')}</button>
        </form>
        {status?.exceptions.map(({ port, mode }) => <div className="appearance-row" key={port}>
          <span><strong className="mono">{port}/tcp</strong> · {t(exceptionLabels[mode])}</span>
          <button className="button small" onClick={() => propose({ type: 'exception', port, exception: null })}>{t('포트 예외 제거')}</button>
        </div>)}
      </details>
    </details>
    {action && <ConfirmDialog title={t(actionLabel)} label={actionLabel} busy={busy} acknowledged={approved} onAcknowledge={setApproved} error={actionError} onCancel={() => setAction(null)} onConfirm={() => void apply()}>
      {action.type === 'enable' && <p>{t(action.enabled ? '허용한 포트를 Windows LAN 주소에서 수신합니다. 기존 방화벽 규칙이 허용하면 다른 기기에서 연결할 수 있습니다.' : 'DockSlate가 연 수신 소켓과 중계 연결을 닫습니다. 방화벽 허용 규칙은 아래 목록에서 별도로 제거할 수 있습니다.')}</p>}
      {action.type === 'admin' && <p>{t('Windows 방화벽 규칙을 관리할 수 있도록 DockSlate를 관리자 권한으로 다시 엽니다.')}</p>}
      {action.type === 'exception' && <><p className="mono">{action.port}/tcp</p><p>{t(action.exception === 'allow' ? '같은 네트워크의 다른 기기가 이 TCP 포트에 접속할 수 있습니다. 컨테이너를 다시 만들어도 유지됩니다.' : action.exception ? '이 TCP 포트의 DockSlate NAT 중계를 중지합니다.' : '이 TCP 포트의 저장된 설정을 지웁니다. 다시 허용하기 전까지 다른 기기에 전달하지 않습니다.')}</p></>}
      {action.type === 'firewall' && <><p className="mono">{action.address}:{action.port} · TCP</p><p>{t(action.allow ? '이 주소와 포트의 DockSlate 연결을 모든 Windows 방화벽 프로필에서 허용합니다. 같은 주소와 포트를 다시 게시할 때도 적용됩니다.' : 'DockSlate에서 승인한 이 주소와 포트의 규칙을 제거합니다.')}</p></>}
    </ConfirmDialog>}
  </section>;
}
