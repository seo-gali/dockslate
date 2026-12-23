import { useEffect, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { ConfirmDialog, ErrorNotice, StatusBadge, errorMessage } from '../components';
import { t } from '../i18n';
import { backend } from '../ipc/client';
import type { HostPortException, HostPortsStatus } from '../ipc/contracts/runtime';

const portStates = {
  local: 'localhost 전용', mirrored: 'WSL 직접 경로 · LAN 확인 필요', unsupported: 'Windows 중계 미지원',
  unverified: 'WSL 경로 확인 필요', guestOnly: 'WSL의 지정 주소에만 게시됨', noInterface: 'Windows LAN 주소 없음',
  candidate: '전달 가능', excluded: 'NAT 중계 제외', directRequired: '원본 IP가 필요한 포트 · NAT 중계 중지',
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
const exceptionLabels = { exclude: 'NAT 중계에서 제외', requireOriginalIp: '원본 클라이언트 IP 필요' } as const;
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
  const actionLabel = action?.type === 'enable' ? (action.enabled ? '포트 전달 켜기' : '포트 전달 끄기')
    : action?.type === 'admin' ? '관리자 권한으로 다시 열기'
    : action?.type === 'exception' ? (action.exception ? '포트 예외 저장' : '포트 예외 제거')
    : action?.allow ? '방화벽에서 허용' : '허용 규칙 제거';
  const mode = status?.mode === 'nat' ? 'NAT' : status?.mode === 'mirrored' ? 'Mirrored' : status?.mode;
  return <section className="settings-panel appearance-panel" aria-label={t('Windows 포트')}>
    <h2>{t('Windows 포트')}</h2>
    <div className="appearance-row">
      <div><strong>{t('다른 기기에서 컨테이너에 접속')}</strong>
        <p className="muted">{t('NAT에서 모든 주소에 게시된 IPv4 TCP 포트를 Windows LAN 주소에 전달합니다. localhost 전용 포트는 기존 범위를 유지합니다.')}</p>
      </div>
      <div className="toolbar">
        {status && <button className="button" onClick={() => propose({ type: 'enable', enabled: !status.enabled })}>{t(status.enabled ? '포트 전달 끄기' : '포트 전달 켜기')}</button>}
        <button className="button" onClick={() => void refresh()}>{t('포트 새로고침')}</button>
      </div>
    </div>
    <div className="appearance-row">
      <span role="status">{refreshing ? t('게시 포트 확인 중…') : t('WSL 네트워크')} {mode && mode !== 'unknown' && <strong>{mode}</strong>}</span>
      {status?.checked && !status.elevated && <button className="button" onClick={() => propose({ type: 'admin' })}>{t('방화벽 관리 열기')}</button>}
    </div>
    {error && <ErrorNotice message={error} onRetry={() => void refresh()} />}
    {status?.preferenceError && <ErrorNotice message={t(status.preferenceError)} onRetry={() => void refresh()} />}
    {status?.firewallFailed && <ErrorNotice message={t("방화벽 조회에 실패했습니다. 표시된 규칙은 마지막 확인 결과입니다.")} onRetry={() => void refresh()} />}
    {status?.connectionLimitReached && <p role="alert">{t("중계 연결이 128개에 도달해 새 연결을 거부했습니다.")}</p>}
    {status?.error && <p className="appearance-row muted">{t(status.error)}</p>}
    {status?.engineAvailable && !status.ports.length && <p className="appearance-row muted">{t('실행 중인 컨테이너에 게시된 포트가 없습니다.')}</p>}
    {status?.ports.map(port => <section className="host-port-group" key={JSON.stringify([port.containerId, port.guestAddress, port.port, port.protocol, port.containerPort])}>
      <div className="appearance-row"><span><strong>{port.container}</strong> · <span className="mono">{port.guestAddress}:{port.port} → {port.containerPort}/{port.protocol}</span></span>
        {port.state !== 'candidate' && <StatusBadge tone="muted">{t(portStates[port.state])}</StatusBadge>}
      </div>
      {port.loopbackListening && <p className="muted host-port-note">{t('Windows localhost 수신 확인됨')}</p>}
      {port.bindings.map(binding => {
        const blocked = binding.firewall === 'ruleConflict' || binding.firewall === 'ruleBlocked' || binding.firewall === 'policyBlock';
        const canAllow = status.elevated && binding.state === 'forwarding' &&
          !status.firewallFailed && !status.firewallChecking && (binding.firewall === 'defaultBlock' || binding.firewall === 'ruleScoped' || binding.firewall === 'ruleInactive' || binding.firewall === 'unknown') &&
          !status.rules.some(rule => rule.address === binding.address && rule.port === port.port);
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
              {canAllow && <button className="button small" onClick={() => propose({ type: 'firewall', address: binding.address, port: port.port, allow: true })}>{t('방화벽에서 허용')}</button>}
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
    <p className="appearance-row muted">{t('NAT 중계는 원본 클라이언트 IP를 전달하지 않습니다. IP별 요청 제한을 사용하는 포트는 원본 IP 필요 예외로 지정하고 WSL 직접 연결을 다른 기기에서 확인하세요.')}</p>
    {action && <ConfirmDialog title={t(actionLabel)} label={actionLabel} busy={busy} acknowledged={approved} onAcknowledge={setApproved} error={actionError} onCancel={() => setAction(null)} onConfirm={() => void apply()}>
      {action.type === 'enable' && <p>{t(action.enabled ? '실행 중인 컨테이너의 해당 포트를 Windows LAN 주소에서 수신합니다. 기존 방화벽 규칙이 허용하면 다른 기기에서 연결할 수 있습니다.' : 'DockSlate가 연 수신 소켓과 중계 연결을 닫습니다. 방화벽 허용 규칙은 아래 목록에서 별도로 제거할 수 있습니다.')}</p>}
      {action.type === 'admin' && <p>{t('Windows 방화벽 규칙을 관리할 수 있도록 DockSlate를 관리자 권한으로 다시 엽니다.')}</p>}
      {action.type === 'exception' && <><p className="mono">{action.port}/tcp</p><p>{t(action.exception ? '이 TCP 포트의 DockSlate NAT 중계를 중지합니다.' : '이 TCP 포트에 Docker의 게시 설정과 저장된 방화벽 승인을 다시 적용합니다.')}</p></>}
      {action.type === 'firewall' && <><p className="mono">{action.address}:{action.port} · TCP</p><p>{t(action.allow ? '이 주소와 포트의 DockSlate 연결을 모든 Windows 방화벽 프로필에서 허용합니다. 같은 주소와 포트를 다시 게시할 때도 적용됩니다.' : 'DockSlate에서 승인한 이 주소와 포트의 규칙을 제거합니다.')}</p></>}
    </ConfirmDialog>}
  </section>;
}
