import { useEffect } from 'react';
import { backend } from './api';
import type { CommandArgs } from './ipc/commands';

type PreviewKind = CommandArgs<'discard_preview'>['kind'];

export function discardPreview(kind: PreviewKind, token?: string | null) {
  if (token) void backend('discard_preview', { kind, token }).catch(() => {});
}

export function usePreviewCleanup(kind: PreviewKind, token?: string | null) {
  useEffect(() => () => discardPreview(kind, token), [kind, token]);
}
