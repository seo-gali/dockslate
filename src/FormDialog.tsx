import { useEffect, useId, useRef, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { Icon } from './components';
import { t } from './i18n';

export function FormDialog({ title, children, action, busy = false, ready = true, danger = false, error, wide = false, onClose, onSubmit }: { title: string; children: ReactNode; action?: string; busy?: boolean; ready?: boolean; danger?: boolean; error?: string | null; wide?: boolean; onClose: () => void; onSubmit?: () => void }) {
  const titleId = useId();
  const dialog = useRef<HTMLFormElement>(null);
  const state = useRef({ busy, onClose });
  state.current = { busy, onClose };
  useEffect(() => {
    const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    (dialog.current?.querySelector<HTMLElement>('input:not(:disabled), select:not(:disabled)') ?? dialog.current?.querySelector<HTMLElement>('button:not(:disabled)'))?.focus();
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !state.current.busy) { event.preventDefault(); state.current.onClose(); }
      if (event.key !== 'Tab') return;
      const elements = [...(dialog.current?.querySelectorAll<HTMLElement>('button:not(:disabled), input:not(:disabled), select:not(:disabled), [tabindex="0"]') ?? [])];
      const first = elements[0], last = elements.at(-1);
      if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last?.focus(); }
      if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first?.focus(); }
    };
    window.addEventListener('keydown', key, true);
    return () => { window.removeEventListener('keydown', key, true); if (previous?.isConnected) previous.focus(); };
  }, []);
  return createPortal(<div className="modal-backdrop"><form ref={dialog} className={`confirm-dialog form-dialog${wide ? ' wide' : ''}`} role="dialog" aria-modal="true" aria-labelledby={titleId} onSubmit={event => { event.preventDefault(); if (!busy && ready) onSubmit?.(); }}>
    <div className="dialog-heading"><h2 id={titleId}>{title}</h2><button type="button" className="icon-button" disabled={busy} onClick={onClose} aria-label={t('닫기')}><Icon name="close" /></button></div>
    <div className="dialog-content">{children}</div>
    {error && <div className="dialog-error" role="alert">{error}</div>}
    {action && <footer><button type="button" className="button" disabled={busy} onClick={onClose}>{t('취소')}</button><button className={`button ${danger ? 'danger-solid' : 'primary'}`} disabled={busy || !ready}>{busy ? t('처리 중…') : action}</button></footer>}
  </form></div>, document.body);
}
