const key = 'dockslate.compaction';
let restored: string | null | undefined;

export function saveCompaction(diskId: string): void {
  try { window.localStorage.setItem(key, JSON.stringify({ diskId, savedAt: Date.now() })); } catch {}
}
export function clearCompaction(): void {
  try { window.localStorage.removeItem(key); } catch {}
}
export function pendingCompaction(): string | null {
  if (restored !== undefined) return restored;
  restored = null;
  try {
    const value = JSON.parse(window.localStorage.getItem(key) ?? 'null');
    if (typeof value?.diskId === 'string' && Date.now() - value.savedAt < 5 * 60 * 1000) restored = value.diskId;
  } catch {}
  clearCompaction();
  return restored ?? null;
}
