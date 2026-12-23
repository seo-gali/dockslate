import type { Details, RunResult } from './ipc/contracts/images';
export type { RunResult } from './ipc/contracts/images';
import { useEffect, useRef, useState } from 'react';
import { backend, refreshDashboardAfterMutation, type DockerImage } from './api';
import { Icon, errorMessage } from './components';
import { ImageRunAdvanced, type RunOptions } from './ImageRunAdvanced';
import RunCommandDialog from './RunCommandDialog';
import { runCommand, type RunPort } from './runCommand';
import { t } from "./i18n";


const emptyPort: RunPort = { containerPort: '', hostPort: '', protocol: 'tcp', hostIp: '127.0.0.1' };

export function ImageRun({ image, blocked, onClose, onCreated, onBusy }: { image: DockerImage; blocked: boolean; onClose: () => void; onCreated: (result: RunResult) => void; onBusy: (busy: boolean) => void }) {
  const [details, setDetails] = useState<Details | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [name, setName] = useState('');
  const [ports, setPorts] = useState<RunPort[]>([]);
  const changePort = (index: number, value: Partial<RunPort>) => setPorts(current => current.map((port, offset) => offset === index ? { ...port, ...value } : port));
  const [running, setRunning] = useState(false);
  const [settingsBusy, setSettingsBusy] = useState(false);
  const [options, setOptions] = useState<RunOptions>({});
  const [networkNone, setNetworkNone] = useState(false);
  const [commandOpen, setCommandOpen] = useState(false);
  const inFlight = useRef(false);
  const section = useRef<HTMLElement>(null);
  const read = async () => {
    setLoading(true); setError(null);
    try {
      const result = await backend('image_details', { id: image.id });
      setDetails(result);
      const first = result.exposedPorts[0]?.split('/');
      if (first) setPorts(current => current.length ? current : [{ ...emptyPort, containerPort: first[0], protocol: first[1] ?? 'tcp' }]);
    } catch (failure) { setError(errorMessage(failure)); }
    finally { setLoading(false); }
  };
  useEffect(() => { void read(); section.current?.scrollIntoView({ block: 'nearest' }); }, [image.id]);
  const run = async () => {
    if (inFlight.current || blocked || loading || settingsBusy || !details) return;
    inFlight.current = true; setRunning(true); onBusy(true); setError(null);
    try {
      const result = await backend('container_run', { imageId: image.id, name: name.trim(), ports: ports.map(port => ({ containerPort: Number(port.containerPort), hostPort: port.hostPort ? Number(port.hostPort) : null, protocol: port.protocol, hostIp: port.hostIp })), options });
      await refreshDashboardAfterMutation();
      onCreated(result);
    } catch (failure) {
      setError(errorMessage(failure));
      await refreshDashboardAfterMutation();
    } finally { inFlight.current = false; setRunning(false); onBusy(false); }
  };
  return <section className="panel image-run-panel" aria-label={t("컨테이너 실행")} ref={section}>
    <div className="section-heading"><h2>{t("컨테이너 실행")}</h2><button type="button" className="icon-button" disabled={running || settingsBusy} onClick={onClose} aria-label={t("실행 설정 닫기")}><Icon name="close" /></button></div>
    <p className="mono" style={{ marginBottom: 12 }}>{image.tags[0] ?? image.id}</p>
    <form onSubmit={event => { event.preventDefault(); void run(); }}>
      <div className="field" style={{ marginBottom: 12 }}><label htmlFor="run-name">{t("컨테이너 이름 · 비워두면 자동 생성")}</label><input id="run-name" className="text-input" value={name} maxLength={128} disabled={running || settingsBusy || blocked} onChange={event => setName(event.target.value)} placeholder={t("예: my-web")} spellCheck={false} /></div>
      <fieldset className="run-ports" disabled={running || settingsBusy || blocked || networkNone}><legend>{t('포트 연결')}</legend>
        {ports.length > 0 && <div className="run-port-row run-port-labels" aria-hidden="true"><span>{t('내 PC 포트')}</span><span>{t('컨테이너 포트')}</span><span>{t('프로토콜')}</span><span>{t('접속 범위')}</span><span /></div>}
        {ports.map((port, index) => <div className="run-port-row" key={index}>
          <input id={index ? undefined : 'run-host-port'} className="text-input" type="number" min="1" max="65535" aria-label={t('내 PC 포트')} value={port.hostPort} placeholder={t('자동')} onChange={event => changePort(index, { hostPort: event.target.value })} />
          <input id={index ? undefined : 'run-container-port'} className="text-input" type="number" min="1" max="65535" required aria-label={t('컨테이너 포트')} value={port.containerPort} placeholder={t('예: 80')} onChange={event => changePort(index, { containerPort: event.target.value })} />
          <select className="text-input" aria-label={t('프로토콜')} value={port.protocol} onChange={event => changePort(index, { protocol: event.target.value })}><option value="tcp">TCP</option><option value="udp">UDP</option></select>
          <select className="text-input" aria-label={t('접속 범위')} value={port.hostIp} onChange={event => changePort(index, { hostIp: event.target.value === '0.0.0.0' ? '0.0.0.0' : '127.0.0.1' })}><option value="127.0.0.1">{t('이 PC만')}</option><option value="0.0.0.0">{t('다른 기기도')}</option></select>
          <button type="button" className="icon-button" aria-label={t('포트 연결 제거')} onClick={() => setPorts(current => current.filter((_, offset) => offset !== index))}><Icon name="close" size={14} /></button>
        </div>)}
        <button type="button" className="button small" disabled={ports.length >= 8} onClick={() => setPorts(current => [...current, { ...emptyPort }])}>{t('포트 추가')}</button>
        {ports.length === 0 && !!details?.exposedPorts.length && <p className="usage-note">{t('이미지가 {ports} 포트를 사용합니다. 내 PC에서 접속하려면 포트를 추가해 주세요.', { ports: details.exposedPorts.join(', ') })}</p>}
        {ports.some(port => port.hostIp === '0.0.0.0') && <p className="usage-note warning">{t('다른 기기에서 접속하려면 설정의 Windows 포트에서 다른 기기 접속을 켜 주세요.')}</p>}
      </fieldset>
      {loading && <p className="usage-note" role="status">{t("이미지 실행 정보를 확인하고 있습니다.")}</p>}
      {error && <div className="dialog-error" role="alert">{error}{!details && <button type="button" className="button small" disabled={loading || running} onClick={() => void read()}>{t("다시 확인")}</button>}</div>}
      <ImageRunAdvanced options={options} onChange={setOptions} disabled={running || blocked || loading} onBusy={value => { setSettingsBusy(value); onBusy(value); }} onNetworkNone={value => { setNetworkNone(value); if (value) setPorts([]); }} />
      <div className="toolbar" style={{ marginTop: 12, marginBottom: 0 }}><button className="button" type="button" disabled={running || settingsBusy || blocked || loading || !details} onClick={event => { if (event.currentTarget.form?.reportValidity()) setCommandOpen(true); }}>{t("실행 명령어 확인")}</button><button className="button primary" disabled={running || settingsBusy || blocked || loading || !details} type="submit"><Icon name="play" size={16} />{running ? t("컨테이너 생성 중…") : t("컨테이너 생성 및 실행")}</button></div>
    </form>
    {commandOpen && <RunCommandDialog command={runCommand({ imageId: image.id, name, ports, options, networkNone })} dockerCommand={runCommand({ imageId: image.id, name, ports, options, networkNone }, 'docker')} onClose={() => setCommandOpen(false)} />}
  </section>;
}
