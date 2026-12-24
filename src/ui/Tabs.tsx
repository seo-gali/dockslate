import { useId, type KeyboardEvent, type ReactNode } from 'react';

type TabItem<T extends string> = readonly [value: T, label: ReactNode, options?: { disabled?: boolean; tooltip?: string }];

function arrows(event: KeyboardEvent<HTMLDivElement>) {
  if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
  const items = [...event.currentTarget.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')];
  const next = items[(items.indexOf(document.activeElement as HTMLButtonElement) + (event.key === 'ArrowRight' ? 1 : -1) + items.length) % items.length];
  if (!next) return;
  event.preventDefault(); next.focus(); next.click();
}

export function Tabs<T extends string>({ label, items, value, onChange, pill = false }: {
  label: string; items: readonly TabItem<T>[]; value: T; onChange: (value: T) => void; pill?: boolean;
}) {
  const id = useId();
  return <div className={pill ? 'segmented' : 'page-tabs'} role={pill ? 'group' : 'tablist'} aria-label={label} onKeyDown={arrows}>
    {items.map(([key, content, options]) => {
      const active = key === value;
      return <button key={`${id}${key}`} type="button" role={pill ? undefined : 'tab'} aria-selected={pill ? undefined : active} aria-pressed={pill ? active : undefined}
        tabIndex={active ? 0 : -1} className={active ? 'active' : ''} disabled={options?.disabled} data-tooltip={options?.tooltip} onClick={() => onChange(key)}>{content}</button>;
    })}
  </div>;
}
