import { useId, type ReactNode } from 'react';
import { Icon } from './components';
import { t } from './i18n';
import { Modal } from './ui/Modal';

export function ContainerDialog({ title, active, onClose, children }: { title: string; active: boolean; onClose: () => void; children: ReactNode }) {
  const titleId = useId();
  return <Modal labelledBy={titleId} active={active} onDismiss={onClose} onBackdrop={onClose}><div className="container-dialog detail-panel"><header className="detail-heading"><h2 id={titleId}>{title}</h2><button data-autofocus className="icon-button" onClick={onClose} data-tooltip={t('컨테이너 상세 닫기')} aria-label={t('컨테이너 상세 닫기')}><Icon name="close" /></button></header><div className="container-dialog-body">{children}</div></div></Modal>;
}
