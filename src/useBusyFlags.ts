import { useState } from 'react';

const keys = ['pull', 'build', 'run', 'edit', 'volume', 'transfer', 'compose', 'disk'] as const;
type BusyKey = typeof keys[number];

export function useBusyFlags() {
  const [flags, setFlags] = useState<ReadonlySet<BusyKey>>(() => new Set());
  const [report] = useState(() => Object.fromEntries(keys.map(key => [key, (busy: boolean) => setFlags(previous => {
    if (previous.has(key) === busy) return previous;
    const next = new Set(previous);
    if (busy) next.add(key); else next.delete(key);
    return next;
  })])) as Record<BusyKey, (busy: boolean) => void>);
  return { has: (...wanted: BusyKey[]) => wanted.some(key => flags.has(key)), report };
}
