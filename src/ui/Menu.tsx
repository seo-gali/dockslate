import { useId, useState, type CSSProperties, type KeyboardEvent, type ReactNode } from 'react';
import { Icon, type IconName } from '../components';

export function Menu({ label, tooltip, icon = 'more', disabled, children }: {
  label: string; tooltip: string; icon?: IconName; disabled?: boolean; children: (close: () => void) => ReactNode;
}) {
  const id = useId();
  const anchor = `--menu${id.replace(/[^\w-]/g, '')}`;
  const [open, setOpen] = useState(false);
  const close = () => document.getElementById(id)?.hidePopover();
  const move = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === 'Tab') { close(); return; }
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
    event.preventDefault();
    const items = [...event.currentTarget.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')];
    items[(items.indexOf(document.activeElement as HTMLButtonElement) + (event.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length]?.focus();
  };
  return <span className="row-menu">
    <button type="button" className="icon-button" popoverTarget={id} style={{ anchorName: anchor } as CSSProperties} data-tooltip={tooltip} aria-label={label} aria-haspopup="menu" aria-expanded={open} disabled={disabled}><Icon name={icon} /></button>
    <div id={id} popover="auto" className="action-menu" role="menu" style={{ positionAnchor: anchor } as CSSProperties} onKeyDown={move}
      onToggle={event => {
        const next = event.newState === 'open';
        setOpen(next);
        if (next) { const element = event.currentTarget; queueMicrotask(() => requestAnimationFrame(() => element.querySelector<HTMLButtonElement>('button:not(:disabled)')?.focus())); }
      }}>{open && children(close)}</div>
  </span>;
}
