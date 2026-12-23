import { useEffect,useRef,useState } from 'react';
import { backend,refreshDashboardAfterMutation } from './api';
import { errorMessage } from './components';
import { t } from './i18n';
import type { ComposeJob,ComposePreview,ComposeRunPreview,ImportFileSelection } from './ipc/contracts/compose';
export type { ComposeJob,ComposePreview,ComposeService,ImportFileSelection } from './ipc/contracts/compose';







interface Options {
  onBusy?: (busy: boolean) => void;
  onDone?: () => void | Promise<void>;
  onDockerfileSelected?: (selection: ImportFileSelection) => void | Promise<void>;
}

export function useComposeImport({ onBusy, onDone, onDockerfileSelected }: Options = {}) {
  const [selection, setSelection] = useState<ImportFileSelection | null>(null);
  const [environmentPath, setEnvironmentPath] = useState<string | null>(null);
  const [trusted, setTrusted] = useState(false);
  const [profiles, setProfiles] = useState<string[]>([]);
  const [requiredVariables, setRequiredVariables] = useState<string[]>([]);
  const [preview, setPreview] = useState<ComposePreview | null>(null);
  const [job, setJob] = useState<ComposeJob | null>(null);
  const [approval, setApproval] = useState<ComposeRunPreview | null>(null);
  const [missingImages, setMissingImages] = useState<string[]>([]);
  const [acknowledged, setAcknowledged] = useState(false);
  const [working, setWorking] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [pollError, setPollError] = useState<string | null>(null);
  const request = useRef(false);
  const reviewAfter = useRef<string | null>(null);
  const polling = useRef(false);
  const refreshed = useRef<string | null>(null);
  const callbacks = useRef({ onDone, onDockerfileSelected });
  callbacks.current = { onDone, onDockerfileSelected };
  const busy = working || refreshing || job?.state === 'running';
  useEffect(() => { onBusy?.(busy); }, [busy, onBusy]);
  const clearSelection = () => {
    setSelection(null); setEnvironmentPath(null); setTrusted(false); setRequiredVariables([]);
    setProfiles([]); setPreview(null); setApproval(null); setAcknowledged(false); setMissingImages([]);
  };
  const poll = async () => {
    if (!job || job.state !== 'running' || polling.current) return;
    polling.current = true;
    try { setJob(await backend('compose_job_status', { id: job.id })); setPollError(null); }
    catch (failure) { setPollError(errorMessage(failure)); }
    finally { polling.current = false; }
  };
  useEffect(() => {
    if (job?.state !== 'running') return;
    const timer = window.setInterval(() => void poll(), 1000);
    return () => window.clearInterval(timer);
  }, [job?.id, job?.state]);
  useEffect(() => {
    if (!job || job.state === 'running' || refreshed.current === job.id) return;
    refreshed.current = job.id;
    if (job.operation === 'run' && job.state === 'completed') clearSelection();
    if (job.operation === 'pull' && job.state === 'completed') setMissingImages([]);
    setRefreshing(true);
    void (async () => {
      try {
        await refreshDashboardAfterMutation();
        await callbacks.current.onDone?.();
      }
      catch (failure) { setError(`작업 후 새로고침 실패: ${errorMessage(failure)}`); }
      finally {
        if (reviewAfter.current === job.id && job.state === 'completed' && preview) {
          await showApproval(preview.token);
        }
        setRefreshing(false);
      }
    })();
  }, [job?.id, job?.state]);
  const choose = async (kind: 'compose' | 'dockerfile') => {
    if (busy || request.current) return;
    request.current = true; setWorking(true); setError(null); setPollError(null);
    let selectedToken: string | null = null;
    try {
      const selected = await backend('compose_pick_file', { kind });
      if (!selected.token || !selected.path) return;
      selectedToken = selected.token;
      if (selection?.token) await backend('compose_discard', { id: selection.token });
      setPreview(null); setJob(null); setApproval(null); setMissingImages([]);
      setSelection(null); setEnvironmentPath(null); setTrusted(false); setRequiredVariables([]);
      if (kind === 'dockerfile') {
        if (!callbacks.current.onDockerfileSelected) throw new Error('Dockerfile 빌드 연결이 없습니다. 이미지 빌드에서 파일을 선택하세요.');
        await callbacks.current.onDockerfileSelected(selected);
        await backend('compose_discard', { id: selected.token });
        selectedToken = null;
        return;
      }
      setProfiles([]);
      setSelection(selected);
      selectedToken = null;
    } catch (failure) {
      setError(errorMessage(failure));
      if (selectedToken) {
        try { await backend('compose_discard', { id: selectedToken }); }
        catch (cleanupFailure) { setError(`${errorMessage(failure)} 파일 잠금 해제 실패: ${errorMessage(cleanupFailure)}`); }
      }
    }
    finally { request.current = false; setWorking(false); }
  };
  const editValues = () => {
    setPreview(null); setJob(null); setApproval(null); setMissingImages([]);
    setError(null); setPollError(null);
  };
  const review = async (id: string, values?: Record<string, string>) => {
    editValues();
    const result = await backend('compose_preview', { id, approved: true, values, profiles });
    if ('missingVariable' in result) {
      const { missingVariable } = result;
      setRequiredVariables(names => names.includes(missingVariable) ? names : [...names, missingVariable]);
      if (values && Object.hasOwn(values, missingVariable)) {
        setError(`${missingVariable}: ${t('입력한 값을 적용할 수 없습니다. 값을 확인하거나 환경 파일을 선택하세요.')}`);
      }
    } else {
      setPreview(result);
    }
  };
  const chooseEnvironment = async () => {
    if (!selection?.token || busy || request.current) return;
    request.current = true; setWorking(true); setError(null);
    try {
      const value = await backend('compose_pick_env_file', { id: selection.token });
      if (value.path) {
        setEnvironmentPath(value.path);
        setRequiredVariables([]);
        if (trusted) await review(selection.token);
      }
    } catch (failure) { setError(errorMessage(failure)); }
    finally { request.current = false; setWorking(false); }
  };
  const load = async (values?: Record<string, string>) => {
    if (!selection?.token || !trusted || busy || request.current) return;
    request.current = true; setWorking(true); setError(null);
    try { await review(selection.token, values); }
    catch (failure) { setError(errorMessage(failure)); }
    finally { request.current = false; setWorking(false); }
  };
  const build = async (start = false) => {
    if (!preview?.hasBuild || busy || request.current) return;
    request.current = true; setWorking(true); setError(null); setPollError(null);
    setApproval(null); setAcknowledged(false); setMissingImages([]);
    try {
      const next = await backend('compose_build_start', { id: preview.token });
      reviewAfter.current = start ? next.id : null;
      setJob(next);
    }
    catch (failure) { setError(errorMessage(failure)); }
    finally { request.current = false; setWorking(false); }
  };
  const prepareRun = async () => {
    if (!preview || busy || request.current) return;
    request.current = true; setWorking(true); setError(null);
    try { await showApproval(preview.token); }
    finally { request.current = false; setWorking(false); }
  };
  const showApproval = async (id: string) => {
    setAcknowledged(false);
    setApproval(null); setMissingImages([]);
    try {
      const result = await backend('compose_run_preview', { id });
      if ('missingImages' in result) setMissingImages(result.missingImages);
      else setApproval(result);
    }
    catch (failure) { setError(errorMessage(failure)); }
  };
  const pull = async () => {
    if (!preview || !missingImages.length || busy || request.current) return;
    request.current = true; setWorking(true); setError(null); setPollError(null);
    try {
      const next = await backend('compose_pull_start', { id: preview.token, references: missingImages });
      if (job && reviewAfter.current === job.id) reviewAfter.current = next.id;
      setJob(next);
    }
    catch (failure) { setError(errorMessage(failure)); }
    finally { request.current = false; setWorking(false); }
  };
  const run = async () => {
    if (!approval || !acknowledged || busy || request.current) return;
    request.current = true; setWorking(true); setError(null);
    try { setJob(await backend('compose_run_start', { approval: approval.previewToken, approved: true })); setPollError(null); }
    catch (failure) { setError(errorMessage(failure)); }
    finally { setApproval(null); setAcknowledged(false); request.current = false; setWorking(false); }
  };
  const discard = async () => {
    if (busy || request.current) return;
    request.current = true; setWorking(true); setError(null);
    try {
      if (selection?.token) await backend('compose_discard', { id: selection.token });
      clearSelection();
      setJob(null); setPollError(null);
    }
    catch (failure) { setError(errorMessage(failure)); }
    finally { request.current = false; setWorking(false); }
  };
  const toggleProfile = (name: string) => {
    if (busy || request.current) return;
    editValues();
    setRequiredVariables([]);
    setProfiles(current => current.includes(name) ? current.filter(item => item !== name) : [...current, name]);
  };
  return { selection, profiles, toggleProfile, environmentPath, trusted, setTrusted, requiredVariables, editValues, chooseEnvironment, load, build, preview, job, approval, missingImages, pull, acknowledged, setAcknowledged, busy, working, refreshing, error, pollError, choose, prepareRun, run, discard, poll, cancelApproval: () => { void discard(); }, supportsDockerfile: !!onDockerfileSelected };
}
