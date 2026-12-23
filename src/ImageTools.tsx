import { useEffect, useState } from 'react';
import { backend, refreshDashboardAfterMutation, type DockerImage } from './api';
import { ErrorNotice, errorMessage } from './components';
import { FormDialog } from './FormDialog';
import { t } from './i18n';

export function ImageTagDialog({ image, onClose, onComplete }: { image: DockerImage; onClose: () => void; onComplete: (message: string) => void }) {
  const [reference, setReference] = useState(image.tags[0] ?? '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const save = async () => {
    setBusy(true); setError(null);
    try { const result = await backend('image_tag', { id: image.id, reference: reference.trim() }); await refreshDashboardAfterMutation(); onComplete(result.message); }
    catch (failure) { setError(errorMessage(failure)); setBusy(false); }
  };
  return <FormDialog title={t('태그 추가')} action={t('추가')} busy={busy} ready={!!reference.trim() && !image.tags.includes(reference.trim())} error={error} onClose={onClose} onSubmit={() => void save()}>
    <div className="field"><label htmlFor="image-tag-reference">{t('새 이미지 이름과 태그')}</label><input id="image-tag-reference" className="text-input" value={reference} maxLength={256} disabled={busy} spellCheck={false} onChange={event => setReference(event.target.value)} placeholder={t('예: ghcr.io/owner/my-app:1.0')} /></div>
  </FormDialog>;
}

export function ImagePushDialog({ image, onBusy, onClose, onComplete }: { image: DockerImage; onBusy: (busy: boolean) => void; onClose: () => void; onComplete: (message: string) => void }) {
  const [reference, setReference] = useState(image.tags[0] ?? '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const first = reference.split('/')[0];
  const server = reference.includes('/') && (/[.:]/.test(first) || first === 'localhost') ? first : 'Docker Hub';
  const push = async () => {
    setBusy(true); onBusy(true); setError(null);
    try { const result = await backend('image_push', { reference, approved: true }); onComplete(result.message); }
    catch (failure) { setError(errorMessage(failure)); setBusy(false); }
    finally { onBusy(false); }
  };
  return <FormDialog title={t('레지스트리에 올리기')} action={t('올리기')} busy={busy} ready={!!reference} error={error} onClose={onClose} onSubmit={() => void push()}>
    <div className="field"><label htmlFor="image-push-reference">{t('올릴 이미지')}</label><select id="image-push-reference" className="text-input" value={reference} disabled={busy} onChange={event => setReference(event.target.value)}>{image.tags.map(tag => <option key={tag} value={tag}>{tag}</option>)}</select></div>
    <p>{t('이미지를 {server}에 업로드합니다. 공개 저장소이면 누구나 받을 수 있습니다.', { server })}</p>
  </FormDialog>;
}

export function RegistryAccounts({ connected, blocked }: { connected: boolean; blocked: boolean }) {
  const [servers, setServers] = useState<string[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  const [working, setWorking] = useState(false);
  const [server, setServer] = useState('docker.io');
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [loginError, setLoginError] = useState<string | null>(null);
  const read = async () => {
    try { setServers(await backend('registry_list')); setError(null); }
    catch (failure) { setError(errorMessage(failure)); }
  };
  useEffect(() => { if (connected) void read(); }, [connected]);
  const close = () => { setOpen(false); setPassword(''); setLoginError(null); };
  const login = async () => {
    setWorking(true); setLoginError(null);
    try { const result = await backend('registry_login', { server: server.trim(), username: username.trim(), password }); setMessage(result.message); close(); await read(); }
    catch (failure) { setLoginError(errorMessage(failure)); setPassword(''); }
    finally { setWorking(false); }
  };
  const logout = async (value: string) => {
    setWorking(true); setError(null);
    try { const result = await backend('registry_logout', { server: value }); setMessage(result.message); await read(); }
    catch (failure) { setError(errorMessage(failure)); }
    finally { setWorking(false); }
  };
  return <section className="panel" aria-label={t('레지스트리 로그인')}>
    <div className="section-heading"><h2>{t('레지스트리 로그인')}</h2><button className="button" disabled={!connected || blocked || working} onClick={() => { setMessage(null); setOpen(true); }}>{t('로그인')}</button></div>
    {error && <ErrorNotice message={error} onRetry={() => void read()} />}
    {message && <p className="success" role="status">{message}</p>}
    {servers?.length ? <ul className="plain-list">{servers.map(value => <li key={value}><strong>{value === 'docker.io' ? 'Docker Hub' : value}</strong><button className="button small" disabled={working || blocked} onClick={() => void logout(value)}>{t('로그아웃')}</button></li>)}</ul> : servers && <p className="muted">{t('로그인한 레지스트리가 없습니다.')}</p>}
    {open && <FormDialog title={t('레지스트리 로그인')} action={t('로그인')} busy={working} ready={!!username.trim() && !!password} error={loginError} onClose={close} onSubmit={() => void login()}>
      <div className="form-fields">
        <div className="field"><label htmlFor="registry-server">{t('레지스트리 주소')}</label><input id="registry-server" className="text-input" value={server} disabled={working} spellCheck={false} onChange={event => setServer(event.target.value)} placeholder="docker.io" /></div>
        <div className="field"><label htmlFor="registry-user">{t('사용자 이름')}</label><input id="registry-user" className="text-input" value={username} disabled={working} autoComplete="off" spellCheck={false} onChange={event => setUsername(event.target.value)} /></div>
        <div className="field"><label htmlFor="registry-password">{t('비밀번호 또는 액세스 토큰')}</label><input id="registry-password" className="text-input" type="password" value={password} disabled={working} autoComplete="off" onChange={event => setPassword(event.target.value)} /></div>
      </div>
      <p>{t('로그인 정보는 DockSlate WSL 배포판의 Docker 설정 파일에 암호화되지 않은 상태로 저장됩니다. 권한을 제한한 액세스 토큰을 사용해 주세요.')}</p>
    </FormDialog>}
  </section>;
}
