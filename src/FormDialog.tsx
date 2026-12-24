import { useId, type ReactNode } from 'react';
import { Icon } from './components';
import { t } from './i18n';
import { Modal } from './ui/Modal';

export function FormDialog({ title, children, action, busy = false, ready = true, danger = false, error, wide = false, onClose, onSubmit }: { title: string; children: ReactNode; action?: string; busy?: boolean; ready?: boolean; danger?: boolean; error?: string | null; wide?: boolean; onClose: () => void; onSubmit?: () => void }) {
  const titleId = useId();
  return <Modal labelledBy={titleId} onDismiss={() => { if (!busy) onClose(); }}><form className={`confirm-dialog form-dialog${wide ? ' wide' : ''}`} onSubmit={event => { event.preventDefault(); if (!busy && ready) onSubmit?.(); }}>
    <div className="dialog-heading"><h2 id={titleId}>{title}</h2><button type="button" className="icon-button" disabled={busy} onClick={onClose} aria-label={t('닫기')}><Icon name="close" /></button></div>
    <div className="dialog-content">{children}</div>
    {error && <div className="dialog-error" role="alert">{error}</div>}
    {action && <footer><button type="button" className="button" disabled={busy} onClick={onClose}>{t('취소')}</button><button className={`button ${danger ? 'danger-solid' : 'primary'}`} disabled={busy || !ready}>{busy ? t('처리 중…') : action}</button></footer>}
  </form></Modal>;
}
