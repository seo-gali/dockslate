import { useCallback, useEffect, useRef, useState } from 'react';
import { backend, refreshDashboardAfterMutation, type Container } from './api';
import { ErrorNotice, Icon, StatusBadge, errorMessage } from './components';
import { FormDialog } from './FormDialog';
import { t } from './i18n';
import type { ContainerChange, ContainerTop } from './ipc/contracts/containers';

function useRead<T>(active: boolean, read: () => Promise<T>) {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const generation = useRef(0);
  const load = useCallback(async () => {
    const current = ++generation.current;
    setLoading(true);
    try { const value = await read(); if (current === generation.current) { setData(value); setError(null); } }
    catch (failure) { if (current === generation.current) setError(errorMessage(failure)); }
    finally { if (current === generation.current) setLoading(false); }
  }, [read]);
  useEffect(() => { if (active) void load(); return () => { generation.current++; }; }, [active, load]);
  return { data, error, loading, load };
}

export function ContainerProcesses({ container, active }: { container: Container; active: boolean }) {
  const running = container.state === 'running';
  const read = useCallback((): Promise<ContainerTop> => backend('container_top', { id: container.id }), [container.id]);
  const query = useRead(active && running, read);
  if (!running) return <p className="muted">{t('컨테이너를 시작하면 프로세스를 볼 수 있습니다.')}</p>;
  return <><div className="section-heading"><h3>{t('프로세스')}</h3><button className="button small" disabled={query.loading} onClick={() => void query.load()}><Icon name="refresh" size={14} />{t('새로고침')}</button></div>
    {query.error && <ErrorNotice message={query.error} onRetry={() => void query.load()} />}
    {!query.data ? query.loading && <p className="loading-line" role="status">{t('불러오는 중…')}</p> : <div className="table-wrap"><table className="data-table process-table" aria-label={t('프로세스')}><thead><tr>{query.data.titles.map(title => <th key={title}>{title}</th>)}</tr></thead><tbody>{query.data.processes.map((process, index) => <tr key={index}>{process.map((value, column) => <td key={column}>{value}</td>)}</tr>)}</tbody></table></div>}
  </>;
}

const changeLabels: Record<ContainerChange['kind'], string> = { added: '추가', changed: '변경', deleted: '삭제' };
export function ContainerChanges({ container, active }: { container: Container; active: boolean }) {
  const read = useCallback(() => backend('container_changes', { id: container.id }), [container.id]);
  const query = useRead(active, read);
  return <><div className="section-heading"><h3>{t('이미지에서 바뀐 파일')}</h3><button className="button small" disabled={query.loading} onClick={() => void query.load()}><Icon name="refresh" size={14} />{t('새로고침')}</button></div>
    {query.error && <ErrorNotice message={query.error} onRetry={() => void query.load()} />}
    {!query.data ? query.loading && <p className="loading-line" role="status">{t('불러오는 중…')}</p> : query.data.total === 0 ? <p className="muted">{t('바뀐 파일이 없습니다.')}</p> : <><div className="table-wrap"><table className="data-table change-table" aria-label={t('이미지에서 바뀐 파일')}><thead><tr><th>{t('구분')}</th><th>{t('경로')}</th></tr></thead><tbody>{query.data.changes.map(change => <tr key={change.path}><td><StatusBadge tone={change.kind === 'added' ? 'success' : change.kind === 'deleted' ? 'danger' : 'muted'}>{t(changeLabels[change.kind])}</StatusBadge></td><td className="mono">{change.path}</td></tr>)}</tbody></table></div>{query.data.total > query.data.changes.length && <p className="usage-note">{t('파일 {total}개 중 {count}개를 표시합니다.', { total: query.data.total, count: query.data.changes.length })}</p>}</>}
  </>;
}

export function CommitDialog({ container, onClose, onComplete }: { container: Container; onClose: () => void; onComplete: (message: string) => void }) {
  const [reference, setReference] = useState(`${container.name.toLowerCase().replace(/[^a-z0-9._-]+/g, '-').replace(/^[^a-z0-9]+/, '') || 'container'}:snapshot`);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const save = async () => {
    setBusy(true); setError(null);
    try { const result = await backend('container_commit', { id: container.id, reference: reference.trim() }); await refreshDashboardAfterMutation(); onComplete(result.message); }
    catch (failure) { setError(errorMessage(failure)); setBusy(false); }
  };
  return <FormDialog title={t('이미지로 저장')} action={t('저장')} busy={busy} ready={!!reference.trim()} error={error} onClose={onClose} onSubmit={() => void save()}>
    <p>{t('{name} 컨테이너의 현재 파일과 설정을 새 이미지로 저장합니다. 볼륨의 데이터는 포함되지 않습니다.', { name: container.name })}</p>
    <div className="field"><label htmlFor="commit-reference">{t('이미지 이름과 태그')}</label><input id="commit-reference" className="text-input" value={reference} maxLength={256} disabled={busy} spellCheck={false} onChange={event => setReference(event.target.value)} /></div>
  </FormDialog>;
}

export function KillDialog({ container, onClose, onConfirm }: { container: Container; onClose: () => void; onConfirm: () => void }) {
  return <FormDialog title={t('컨테이너 강제 종료')} action={t('강제 종료')} danger onClose={onClose} onSubmit={onConfirm}>
    <p>{t('{name} 컨테이너를 정리 과정 없이 바로 종료합니다. 저장하지 않은 데이터는 사라질 수 있습니다.', { name: container.name })}</p>
  </FormDialog>;
}

export function ProjectLogsDialog({ project, onClose }: { project: string; onClose: () => void }) {
  const [content, setContent] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [follow, setFollow] = useState(true);
  const view = useRef<HTMLPreElement>(null);
  useEffect(() => {
    let disposed = false, timer = 0;
    const read = async () => {
      try { const result = await backend('project_logs', { project }); if (!disposed) { setContent(result.content); setError(null); } }
      catch (failure) { if (!disposed) setError(errorMessage(failure)); }
      if (!disposed && follow) timer = window.setTimeout(() => void read(), 3000);
    };
    void read();
    return () => { disposed = true; window.clearTimeout(timer); };
  }, [project, follow]);
  useEffect(() => { if (follow && view.current) view.current.scrollTop = view.current.scrollHeight; }, [content, follow]);
  return <FormDialog title={t('{name} 로그', { name: project })} wide error={error} onClose={onClose}>
    <div className="toolbar"><label className="checkbox-control"><input type="checkbox" checked={follow} onChange={event => setFollow(event.target.checked)} />{t('자동 갱신')}</label></div>
    <pre className="logs project-logs" ref={view} tabIndex={0} aria-label={t('프로젝트 로그')}>{content === null ? error ? '' : t('불러오는 중…') : content || t('기록된 로그가 없습니다.')}</pre>
  </FormDialog>;
}
