import { useId, useState } from 'react';
import { Icon, errorMessage } from './components';
import { t } from "./i18n";
import { Modal } from './ui/Modal';
import { Tabs } from './ui/Tabs';


export default function RunCommandDialog({ command: powershell, dockerCommand, onClose }: { command: string; dockerCommand: string; onClose: () => void }) {
  const titleId = useId();
  const [tab, setTab] = useState<'docker' | 'powershell'>('docker');
  const command = tab === 'docker' ? dockerCommand : powershell;
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const copy = async () => {
    setError(null);
    try { await navigator.clipboard.writeText(command); setCopied(true); }
    catch (failure) { setError(t('명령어를 복사하지 못했습니다. {error}', { error: errorMessage(failure) })); }
  };
  return <Modal labelledBy={titleId} onDismiss={onClose}><div className="confirm-dialog wide"><div className="dialog-heading"><h2 id={titleId}>{t("실행 명령어 확인")}</h2><button data-autofocus className="icon-button" type="button" onClick={onClose} aria-label={t("명령어 확인 닫기")}><Icon name="close" /></button></div><div className="dialog-content"><Tabs label={t('명령어 형식')} value={tab} onChange={value => { setTab(value); setCopied(false); }} items={[['docker', 'Docker (WSL)'], ['powershell', 'PowerShell']]} /><p>{tab === 'docker' ? t('DockSlate WSL 내부에서 실행하는 Docker 명령어입니다.') : t("현재 설정에 해당하는 PowerShell 7.3 이상 명령어입니다.")}</p><textarea className="text-input mono selectable" style={{ width: '100%', minHeight: 300, resize: 'vertical', lineHeight: 1.65, marginTop: 12 }} rows={17} value={command} readOnly aria-label={tab === 'docker' ? t('Docker 실행 명령어') : t("PowerShell 실행 명령어")} spellCheck={false} />{error && <p className="danger" role="alert">{error}</p>}{copied && <p role="status">{t("명령어를 복사했습니다.")}</p>}</div><footer><button className="button" type="button" onClick={onClose}>{t("닫기")}</button><button className="button primary" type="button" onClick={() => void copy()}><Icon name="copy" size={15} />{copied ? t("복사됨") : t("명령어 복사")}</button></footer></div></Modal>;
}
