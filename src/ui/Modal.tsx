import { useLayoutEffect, useRef, type ReactNode } from 'react';
import { createPortal } from 'react-dom';

const reducedMotion = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches;

function fadeOut(element: HTMLDialogElement) {
  if (reducedMotion() || !element.open) return;
  const ghost = element.cloneNode(true) as HTMLDialogElement;
  ghost.removeAttribute('open');
  ghost.removeAttribute('aria-labelledby');
  ghost.setAttribute('aria-hidden', 'true');
  ghost.inert = true;
  ghost.classList.add('closing');
  for (const node of ghost.querySelectorAll('[id],[role]')) { node.removeAttribute('id'); node.removeAttribute('role'); }
  document.body.append(ghost);
  window.setTimeout(() => ghost.remove(), 150);
}

export function Modal({ labelledBy, className = '', active = true, onDismiss, onBackdrop, children }: {
  labelledBy: string; className?: string; active?: boolean; onDismiss?: () => void; onBackdrop?: () => void; children: ReactNode;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const element = dialog.current;
    if (!active || !element) return;
    const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    element.showModal();
    (element.querySelector<HTMLElement>('[data-autofocus]:not(:disabled)') ?? element.querySelector<HTMLElement>('input:not(:disabled), select:not(:disabled)') ?? element.querySelector<HTMLElement>('button:not(:disabled)'))?.focus();
    return () => {
      fadeOut(element);
      element.close();
      if (previous?.isConnected && !previous.closest('[hidden]')) previous.focus();
    };
  }, [active]);
  return createPortal(<dialog ref={dialog} className={`modal ${className}`} aria-labelledby={labelledBy}
    onCancel={event => { event.preventDefault(); onDismiss?.(); }}
    onKeyDown={event => {
      if (event.key !== 'Escape' || event.defaultPrevented) return;
      event.preventDefault(); event.stopPropagation(); onDismiss?.();
    }}
    onPointerDown={event => { if (event.target === event.currentTarget) onBackdrop?.(); }}>{children}</dialog>, document.body);
}
