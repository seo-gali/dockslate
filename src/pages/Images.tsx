import { listen } from '@tauri-apps/api/event';
import { Fragment,useEffect,useRef,useState,type RefObject } from 'react';
import { OperationNotice,type Operation } from '../actions';
import { backend,refreshDashboardAfterMutation,useBackendQuery,type DockerImage } from '../api';
import { EngineGate,type EngineProps } from '../App';
import { ContainerReferences,ErrorNotice,Icon,PageHeader,Pagination,SearchInput,StatePanel,StatusBadge,errorMessage,formatBytes,formatDate } from '../components';
import { t } from "../i18n";
import ImagePullDialog,{ type PullProgress } from '../ImagePullDialog';
import ImageRemovalDialog from '../ImageRemovalDialog';
import { ImagePushDialog,ImageTagDialog,RegistryAccounts } from '../ImageTools';
import { ImageRun,type RunResult } from '../ImageRun';
import type { RegistryImage } from '../ipc/contracts/images';
import { ResizableTable } from '../ResizableColumns';
import { TableFilters,useTableRows } from '../TableRows';




function RegistrySearch({ busy, connected, openSettings, onSelect }: {
  busy: boolean;
  connected: boolean;
  openSettings?: () => void;
  onSelect: (name: string) => void;
}) {
  const [term, setTerm] = useState('');
  const [searchedTerm, setSearchedTerm] = useState('');
  const [results, setResults] = useState<RegistryImage[] | null>(null);
  const registryRows = useTableRows(results ?? [], [{ value: image => image.name }, { value: image => image.starCount }, null]);
  const [searching, setSearching] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const inFlight = useRef(false);
  const generation = useRef(0);
  useEffect(() => () => { generation.current++; }, []);
  const changeTerm = (value: string) => {
    generation.current++;
    setTerm(value);
    setResults(null);
    setSearchedTerm('');
    setFailure(null);
  };
  const searchRegistry = async () => {
    if (!term.trim() || busy || inFlight.current) return;
    inFlight.current = true;
    setSearching(true);
    setFailure(null);
    setResults(null);
    const requestedTerm = term.trim();
    const current = ++generation.current;
    setSearchedTerm(requestedTerm);
    try {
      const value = await backend('image_search', { term: requestedTerm });
      if (current === generation.current) setResults(value);
    } catch (error) { if (current === generation.current) setFailure(`Docker Hub 검색 실패: ${errorMessage(error)}`); }
    finally { setSearching(false); inFlight.current = false; }
  };
  return <section className="panel registry-search-panel" aria-label={t("Docker Hub 이미지 검색")}>
    <div className="section-heading"><h2>{t("Docker Hub 이미지 검색")}</h2></div>
    {!connected && <p className="usage-note" style={{ marginBottom: 12 }}>{t("Docker Hub 검색은 DockSlate 엔진을 통해 실행합니다. Settings에서 런타임을 시작해 주세요.") + " "}{openSettings && <button type="button" className="inline-link" onClick={openSettings}>{t("엔진 설정")}</button>}</p>}
    <div id="registry-search-body">
    <form className="toolbar" style={{ alignItems: 'flex-end' }} onSubmit={event => { event.preventDefault(); void searchRegistry(); }}>
      <div className="field"><label htmlFor="registry-search">{t("Docker Hub 검색어")}</label><input id="registry-search" className="text-input" value={term} maxLength={128} disabled={busy || searching} onChange={event => changeTerm(event.target.value)} placeholder={t("예: nginx, postgres, hashicorp/consul")} spellCheck={false} /></div>
      <button className="button" type="submit" disabled={!term.trim() || busy || searching}><Icon name="search" size={16} />{searching ? t("Docker Hub 검색 중…") : t("Docker Hub 검색")}</button>
    </form>
    {searching && <p className="loading-line" role="status">{t("Docker Hub에서 “")}{searchedTerm}{t("” 검색 결과를 조회합니다.")}</p>}
    {failure && <ErrorNotice message={failure} onRetry={() => void searchRegistry()} />}
    {results && <>
      <div className="section-heading"><span className="muted">“{searchedTerm}{t("” · 최대 25개 중") + " "}{results.length}{t("개 결과")}</span></div>
      {results.length === 0 ? <StatePanel icon="search" title={t("Docker Hub 검색 결과가 없습니다")} description={t("이미지 이름이나 네임스페이스를 확인하고 다시 검색하세요.")} /> : <div className="table-wrap" style={{ maxHeight: 320, marginBottom: 12 }}><ResizableTable storageKey="hub-search" controls={registryRows} widths={[560,100,100]} className="data-table" style={{ minWidth: 540 }} aria-label={t("Docker Hub 검색 결과")}><thead><tr><th>{t("이미지 / 설명")}</th><th style={{ width: 100 }}>{t("Stars")}</th><th style={{ width: 140 }}>{t("이미지 선택")}</th></tr></thead><tbody>{registryRows.rows.map(image => <tr key={image.name}><td><strong>{image.name}</strong>{image.isOfficial && <span style={{ marginLeft: 8 }}><StatusBadge tone="accent">{t("Official")}</StatusBadge></span>}<span className="cell-subtext" style={{ whiteSpace: 'normal', overflowWrap: 'anywhere', maxWidth: 620 }}>{image.description || t("설명 없음")}</span></td><td>{image.starCount.toLocaleString()}</td><td><button type="button" className="button small" disabled={busy} aria-label={t("{p1} 이미지 선택", { p1: image.name })} onClick={() => onSelect(`${image.name}:latest`)}>{t("선택")}</button></td></tr>)}</tbody></ResizableTable></div>}
    </>}
    </div>
  </section>;
}

function PullForm({ reference, onReference, busy, pulling, onPull, onClose, referenceInput }: {
  reference: string;
  onReference: (value: string) => void;
  busy: boolean;
  pulling: boolean;
  onPull: () => void;
  onClose: () => void;
  referenceInput: RefObject<HTMLInputElement | null>;
}) {
  return <section className="panel" aria-label={t("이미지 Pull")}>
    <div className="section-heading"><h2>{t("이미지 Pull")}</h2><button type="button" className="icon-button" disabled={busy} onClick={onClose} data-tooltip={t("Pull 입력 닫기")} aria-label={t("Pull 입력 닫기")}><Icon name="close" /></button></div>
    <form className="toolbar pull-form" style={{ alignItems: 'flex-end', marginBottom: 0 }} onSubmit={event => { event.preventDefault(); onPull(); }}>
      <div className="field"><label htmlFor="image-reference">{t("Pull할 이미지 참조 · 태그 수정 또는 직접 입력")}</label><input ref={referenceInput} id="image-reference" className="text-input mono" value={reference} maxLength={256} disabled={busy} onChange={event => onReference(event.target.value)} placeholder={t("예: nginx:1.28 또는 ghcr.io/owner/image:tag")} spellCheck={false} /></div>
      <button type="submit" className="button primary" disabled={!reference.trim() || busy}>{pulling ? t("Pull 진행 중…") : t("Pull 실행")}</button>
    </form>

  </section>;
}

export default function Images(props: EngineProps & { building: boolean; onRunBusy?: (busy: boolean) => void; onPullBusy?: (busy: boolean) => void; onContainerCreated?: (result: RunResult) => void }) {
  const query = useBackendQuery('images_list', undefined, props.engine?.state === 'connected');
  const [search, setSearch] = useState('');
  const [page, setPage] = useState(0);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [showPull, setShowPull] = useState(false);

  const [reference, setReference] = useState('');
  const referenceInput = useRef<HTMLInputElement>(null);
  const [pulling, setPulling] = useState(false);
  const [pullProgress, setPullProgress] = useState<PullProgress | null>(null);
  const pullFlight = useRef(false);
  const [operation, setOperation] = useState<Operation>(null);
  const [tab, setTab] = useState<'local' | 'registry'>('local');
  const [runImage, setRunImage] = useState<DockerImage | null>(null);
  const [runningContainer, setRunningContainer] = useState(false);
  const [removalImages, setRemovalImages] = useState<DockerImage[] | null>(null);
  const [removalBusy, setRemovalBusy] = useState(false);
  const [tool, setTool] = useState<{ kind: 'tag' | 'push'; image: DockerImage } | null>(null);
  const [pushing, setPushing] = useState(false);
  const transferring = pulling || pushing;
  const busy = removalImages !== null || props.building || runningContainer || !!props.mutationBlocked;
  useEffect(() => { props.onRunBusy?.(runningContainer || removalBusy); }, [runningContainer, removalBusy, props.onRunBusy]);
  useEffect(() => { props.onPullBusy?.(transferring); }, [transferring, props.onPullBusy]);
  useEffect(() => { if (showPull) referenceInput.current?.focus(); }, [showPull]);
  const matches = (() => {
    const term = search.trim().toLowerCase();
    return (query.data ?? []).filter(image => `${image.id} ${image.tags.join(' ')}`.toLowerCase().includes(term));
  })();
  const imageRows = useTableRows(matches, [null, { value: image => image.tags.join(' ') || image.id }, { value: image => image.size }, { value: image => image.containers > 0 ? '사용 중' : image.containers === 0 ? '미사용' : '사용 상태 미확인', enum: true }, { value: image => image.created }, null]);
  const filtered = imageRows.rows;
  useEffect(() => { setPage(0); }, [search, imageRows.revision]);
  const currentPage = Math.min(page, Math.max(0, Math.ceil(filtered.length / 50) - 1));
  const visible = filtered.slice(currentPage * 50, (currentPage + 1) * 50);
  const selectable = filtered;
  const unused = filtered.filter(image => image.containers === 0).slice(0, 100);
  const selection = (query.data ?? []).filter(image => selected.has(image.id));
  const toggle = (id: string) => setSelected(previous => { const next = new Set(previous); if (next.has(id)) next.delete(id); else next.add(id); return next; });
  const pull = async () => {
    if (!reference.trim() || busy || transferring || pullFlight.current) return;
    pullFlight.current = true;
    const requested = reference.trim(), requestId = crypto.randomUUID();
    setPulling(true); setOperation(null);
    setPullProgress({requestId, reference: requested, phase: 'connecting', status: '', layers: [], receivedBytes: 0, totalBytes: null});
    let unlisten: (() => void) | undefined, finished = false;
    try {
      unlisten = await listen<PullProgress>('image-pull-progress', event => {
        if (!finished && event.payload.requestId === requestId) setPullProgress(event.payload);
      });
      await backend('image_pull', { reference: requested, requestId });
      finished = true;
      setPullProgress(previous => previous && {...previous, phase: 'completed', error: undefined});
      setReference(''); setShowPull(false);
    } catch (failure) {
      finished = true;
      setPullProgress(previous => previous && {...previous, phase: 'failed', error: errorMessage(failure)});
    } finally {
      unlisten?.(); setPulling(false); pullFlight.current = false;
      void refreshDashboardAfterMutation();
    }
  };
  const remove = (ids: string[]) => {
    if (busy) return;
    const targets = (query.data ?? []).filter(image => ids.includes(image.id));
    if (!targets.length) return;
    setOperation(null); setRemovalImages(targets);
  };
  return <><PageHeader title={t("Images")} /><OperationNotice operation={operation} onDismiss={() => setOperation(null)} /><div className="page-tabs" role="tablist" aria-label={t('이미지 보기')}><button role="tab" aria-selected={tab === 'local'} className={tab === 'local' ? 'active' : ''} onClick={() => setTab('local')}>{t('로컬 이미지')}</button><button role="tab" aria-selected={tab === 'registry'} className={tab === 'registry' ? 'active' : ''} onClick={() => setTab('registry')}>Docker Hub</button></div><div hidden={tab !== 'registry'}><RegistrySearch connected={props.engine?.state === 'connected'} openSettings={props.openRuntimeSettings} busy={busy || query.loading || props.engine?.state !== 'connected'} onSelect={value => { setReference(value); setShowPull(true); referenceInput.current?.focus(); }} />{showPull && <PullForm reference={reference} onReference={setReference} busy={busy || transferring || query.loading} pulling={pulling} onPull={() => void pull()} onClose={() => setShowPull(false)} referenceInput={referenceInput} />}<RegistryAccounts connected={props.engine?.state === 'connected'} blocked={busy || transferring} /></div><div className="list-pane" hidden={tab !== 'local'}><EngineGate {...props}><div className="section-heading"><div><h2>{t("로컬 이미지")}</h2></div></div><div className="toolbar"><SearchInput value={search} onChange={setSearch} placeholder={t("로컬 이미지 이름, 태그, ID 검색…")} /><button className="button" disabled={busy || query.loading || !unused.length} onClick={() => setSelected(new Set(unused.map(image => image.id)))}>{t('미사용 이미지 선택')}</button><button className="button danger-button" disabled={selection.length === 0 || busy || query.loading} onClick={() => void remove(selection.map(image => image.id))}><Icon name="trash" size={15} />{t("선택 삭제")}{selection.length > 0 ? ` (${selection.length})` : ''}</button></div>{query.error && <ErrorNotice message={query.error} onRetry={() => void query.reload()} />}{query.loading && !query.data ? <StatePanel busy title={t("이미지 조회 중")} /> : query.data?.length === 0 ? <StatePanel icon="images" title={t("이미지가 없습니다")} description={t("Docker Hub에서 이미지를 검색하고 선택해 받으세요.")} /> : query.data && matches.length === 0 ? <StatePanel icon="search" title={t("검색 결과가 없습니다")} description={t("이미지 이름, 태그 또는 ID를 확인해 보세요.")}><button className="button" onClick={() => setSearch('')}>{t("검색 초기화")}</button></StatePanel> : query.data && <><div className="section-heading"><span className="muted small-text">{filtered.length.toLocaleString()}{t("개 이미지 · 참조 컨테이너와 실제 상태를 검사한 뒤 삭제를 승인합니다.")}</span>{query.loading && <span className="muted small-text">{t("목록 갱신 중…")}</span>}</div><TableFilters controls={imageRows} labels={{3:t("사용 상태")}} /><div className="table-wrap"><ResizableTable storageKey="images" controls={imageRows} widths={[44,360,100,220,190,260]} className="data-table" style={{ minWidth: 760 }}><thead><tr><th style={{ width: 44 }}><input type="checkbox" disabled={busy || query.loading || selectable.length === 0} checked={selectable.length > 0 && selectable.every(image => selected.has(image.id))} aria-label={t("검색 결과의 이미지 모두 선택")} onChange={event => setSelected(previous => { const next = new Set(previous); for (const image of selectable) { if (event.target.checked) next.add(image.id); else next.delete(image.id); } return next; })} /></th><th>{t("Repository / Tag")}</th><th style={{ width: 100 }}>{t("Size")}</th><th style={{ width: 135 }}>{t("사용 상태")}</th><th style={{ minWidth: 130 }}>{t("Created")}</th><th style={{ width: 260 }} aria-label={t("이미지 작업")} /></tr></thead><tbody>{visible.map(image => <Fragment key={image.id}><tr className={selected.has(image.id) ? 'selected' : ''}><td><input type="checkbox" disabled={busy || query.loading} checked={selected.has(image.id)} onChange={() => toggle(image.id)} aria-label={t("{p1} 선택", { p1: image.tags[0] ?? image.id })} data-tooltip={image.containers !== 0 ? t("참조 컨테이너를 검사할 삭제 대상 선택") : t("삭제 대상 선택")} /></td><td><div className="cell-stack">{(image.tags.length ? image.tags : [t("태그 없음")]).map(tag => <span key={tag}>{tag}</span>)}</div><span className="cell-subtext">{image.id}</span></td><td>{formatBytes(image.size)}</td><td><StatusBadge tone={image.containers === 0 ? 'muted' : image.containers > 0 ? 'accent' : 'warning'}>{image.containers === 0 ? t("미사용") : image.containers > 0 ? t("{p1}개에서 참조", { p1: image.containers }) : t("사용 상태 미확인")}</StatusBadge><ContainerReferences containers={image.references ?? []} /></td><td className="muted date-cell">{formatDate(image.created)}</td><td className="cell-actions"><button className="button small" disabled={busy || query.loading} onClick={() => setRunImage(current => current?.id === image.id ? null : image)} aria-expanded={runImage?.id === image.id} aria-controls={"run-image-" + image.id.replace(/^sha256:/, "")} aria-label={t("{p1} 컨테이너 실행", { p1: image.tags[0] ?? image.id })}><Icon name="play" size={14} />{t("실행")}</button><button className="button small" disabled={busy || query.loading} aria-label={(image.tags[0] ?? image.id) + ' · ' + t('태그')} onClick={() => setTool({ kind: 'tag', image })}>{t('태그')}</button><button className="button small" disabled={busy || transferring || query.loading || !image.tags.length} aria-label={(image.tags[0] ?? image.id) + ' · ' + t('올리기')} onClick={() => setTool({ kind: 'push', image })}>{t('올리기')}</button><button className="icon-button danger" disabled={busy || query.loading} onClick={() => remove([image.id])} data-tooltip={image.containers !== 0 ? t("참조 컨테이너와 삭제 가능 상태 확인") : t("이미지 삭제 확인")} aria-label={t("{p1} 삭제", { p1: image.tags[0] ?? image.id })}><Icon name="trash" size={16} /></button></td></tr>{runImage?.id === image.id && <tr className="image-run-row"><td colSpan={6} id={"run-image-" + image.id.replace(/^sha256:/, "")}><ImageRun image={runImage} blocked={removalImages !== null || props.building || props.engine?.state !== 'connected'} onClose={() => setRunImage(null)} onBusy={setRunningContainer} onCreated={result => { setRunImage(null); props.onContainerCreated?.(result); }} /></td></tr>}</Fragment>)}</tbody></ResizableTable></div><Pagination page={currentPage} count={filtered.length} onPage={setPage} /></>}</EngineGate></div>{tool?.kind === 'tag' && <ImageTagDialog image={tool.image} onClose={() => setTool(null)} onComplete={message => { setTool(null); setOperation({ tone: 'success', message }); }} />}{tool?.kind === 'push' && <ImagePushDialog image={tool.image} onBusy={setPushing} onClose={() => setTool(null)} onComplete={message => { setTool(null); setOperation({ tone: 'success', message }); }} />}{removalImages && <ImageRemovalDialog images={removalImages} onBusy={setRemovalBusy} onClose={() => setRemovalImages(null)} onComplete={result => { setSelected(previous => new Set([...previous].filter(id => !result.deleted.includes(id)))); setOperation({ tone: result.failed.length ? 'danger' : 'success', message: result.message + (result.failed.length ? ' · ' + result.failed.map(failure => failure.id + ': ' + failure.error).join(' / ') : '') }); }} />}{pullProgress && <ImagePullDialog progress={pullProgress} active={props.active !== false} onClose={() => setPullProgress(null)} />}</>;
}
