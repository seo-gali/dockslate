import { Fragment,lazy,Suspense,useCallback,useEffect,useMemo,useRef,useState } from 'react';
import { EngineGate,type ContainerOpenRequest,type ContainerShowRequest,type EngineProps } from '../App';
import { CommitDialog,KillDialog,ProjectLogsDialog } from '../ContainerTools';
import { ContainerUsage } from '../ContainerUsage';
import { ResizableTable,type ResizableColumn } from '../ResizableColumns';
import { TableFilters,useTableRows } from '../TableRows';
import { OperationNotice,useDestructiveAction,type Operation } from '../actions';
import { backend,refreshDockerChanges,updateContainerStatuses,useBackendQuery,useContainerMetrics,type Container,type ContainerBatchResult } from '../api';
import { createContainerActionQueue } from '../container-action-queue';
import { groupVisibleContainers, indexContainers } from '../container-index';
import { errorMessage,ErrorNotice,formatComposeProject,Icon,PageHeader,Pagination,SearchInput,StatePanel,type IconName } from '../components';
import { connectionAddress,webPort } from '../containerPorts';
import { ContainerDetail,type DetailTab } from '../containers/ContainerDetail';
import { ContainerRow,type ContainerAction,type PublishedPort } from '../containers/ContainerRow';
import { isActive,isStopped,stateLabel } from '../containers/state';
import { t } from '../i18n';
const ContainerEdit = lazy(() => import('../ContainerEdit'));

const projectActions: readonly (readonly ['start' | 'stop' | 'restart', string, IconName])[] = [['start','시작','play'],['stop','중지','stop'],['restart','재시작','refresh']];
const columnSpecs: ResizableColumn[] = [
  {id:'select',width:40,minWidth:40,maxWidth:40},
  {id:'name',width:210,minWidth:72,maxWidth:720}, {id:'status',width:110,minWidth:92,maxWidth:300},
  {id:'image',width:240,minWidth:80,maxWidth:900}, {id:'ports',width:250,minWidth:112,maxWidth:800},
  {id:'cpu',width:90,minWidth:60,maxWidth:250}, {id:'memory',width:125,minWidth:80,maxWidth:350},
  {id:'actions',width:78,minWidth:78,maxWidth:78},
];

export default function Containers(props: EngineProps & { streamsPaused: boolean; openRequest?: ContainerOpenRequest | null; showRequest?: ContainerShowRequest | null; onEditBusy: (busy: boolean) => void }) {
  const query = useBackendQuery('containers_list', undefined, props.engine?.state === 'connected');
  const images = useBackendQuery('images_list', undefined, props.engine?.state === 'connected');
  const imageNames = useMemo(() => new Map((images.data ?? []).map(image => [image.id, image.tags[0] ?? image.id])), [images.data]);
  const { byId, byProject } = useMemo(() => indexContainers(query.data ?? []), [query.data]);
  const [search, setSearch] = useState('');
  const [tablePage, setTablePage] = useState(0);
  const [grouped, setGrouped] = useState(true);
  const [collapsedGroups, setCollapsedGroups] = useState<Set<string>>(new Set());
  const [checked, setChecked] = useState<Set<string>>(new Set());
  const [detail, setDetail] = useState<{ id: string; tab: DetailTab; sequence: number } | null>(null);
  const selectedId = detail?.id ?? null;
  const [createdId, setCreatedId] = useState<string | null>(null);
  const focusCreated = useRef(false);
  const metrics = useContainerMetrics(props.active !== false);
  const metricsById = useMemo(() => new Map(metrics.data?.samples.map(sample => [sample.id, sample]) ?? []), [metrics.data]);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editBusy, setEditBusy] = useState(false);
  const editBusyChanged = useCallback((value: boolean) => { setEditBusy(value); props.onEditBusy(value); }, [props.onEditBusy]);
  const [pending, setPending] = useState<Map<string, 'queued' | 'running'>>(new Map());
  const [actionQueue] = useState(() => createContainerActionQueue(setPending));
  const [operation, setOperation] = useState<Operation>(null);
  const destructive = useDestructiveAction(() => {});
  const [tool, setTool] = useState<{ kind: 'commit' | 'kill'; container: Container } | null>(null);
  const [logProject, setLogProject] = useState<string | null>(null);
  const busy = editBusy || destructive.busy || !!props.mutationBlocked;
  const protectedBusy = busy || pending.size > 0;
  useEffect(() => {
    if (!props.openRequest) return;
    setSearch(''); containerRows.clearFilters(); setDetail(null); setCreatedId(props.openRequest.id); focusCreated.current = true; setTablePage(Math.max(0, Math.floor((query.data?.findIndex(row => row.id === props.openRequest!.id) ?? 0) / 50)));
    setOperation({ tone: props.openRequest.started ? 'success' : 'danger', message: props.openRequest.started ? props.openRequest.name + ' · ' + t('컨테이너를 생성했습니다.') : props.openRequest.message });
  }, [props.openRequest?.sequence]);
  useEffect(() => {
    if (!props.showRequest) return;
    setCreatedId(null); setDetail({ id: props.showRequest.id, tab: props.showRequest.tab, sequence: props.showRequest.sequence });
  }, [props.showRequest?.sequence]);
  const hasCompose = byProject.size > 0;
  const selected = selectedId === null ? null : byId.get(selectedId) ?? null;
  useEffect(() => {
    if (!focusCreated.current || !createdId || props.active === false) return;
    const project = byId.get(createdId)?.composeProject ?? '';
    if (grouped && hasCompose && collapsedGroups.has(project)) { setCollapsedGroups(previous => { const next = new Set(previous); next.delete(project); return next; }); return; }
    const row = document.querySelector<HTMLTableRowElement>('.container-table tr[data-container-id="' + CSS.escape(createdId) + '"]');
    if (row) { row.scrollIntoView({block:'nearest'}); row.querySelector<HTMLButtonElement>('.name-button')?.focus({preventScroll:true}); focusCreated.current = false; }
  }, [createdId, byId, props.active, grouped, hasCompose, collapsedGroups]);
  const matches = useMemo(() => {
    const containers = query.data ?? [];
    const term = search.trim().toLowerCase();
    return term ? containers.filter(container => `${container.name} ${container.id} ${container.image} ${imageNames.get(container.image) ?? ''} ${container.composeProject ?? ''}`.toLowerCase().includes(term)) : containers;
  }, [query.data, imageNames, search]);
  const containerRows = useTableRows(matches, [null, { value: container => container.name }, { value: container => container.state, enum: true, label: state => stateLabel(state) }, { value: container => imageNames.get(container.image) ?? container.image }, { value: container => container.ports }, { value: container => metricsById.get(container.id)?.cpuPercent }, { value: container => metricsById.get(container.id)?.memoryUsageBytes }, null]);
  const filtered = containerRows.rows;
  const selection = filtered.filter(container => checked.has(container.id));
  const stopped = filtered.filter(isStopped).slice(0, 100);
  const selectedPending = selection.some(container => pending.has(container.id));
  const activeSelection = selection.filter(isActive).length;
  const toggleChecked = useCallback((id: string) => setChecked(previous => { const next = new Set(previous); if (next.has(id)) next.delete(id); else next.add(id); return next; }), []);
  useEffect(() => { setChecked(new Set()); }, [search, containerRows.filterRevision]);
  useEffect(() => { setChecked(previous => new Set([...previous].filter(id => byId.has(id)))); }, [byId]);
  const currentPage = Math.min(tablePage, Math.max(0, Math.ceil(filtered.length / 50) - 1));
  const visible = filtered.slice(currentPage * 50, (currentPage + 1) * 50);
  useEffect(() => { setTablePage(0); }, [search, containerRows.revision]);
  const groups = grouped && hasCompose ? groupVisibleContainers(visible) : [['', visible] as const];
  const action = async (container: Container, value: ContainerAction, confirmed = false) => {
    if (busy || pending.has(container.id)) return;
    if (['edit', 'delete', 'force-delete', 'commit'].includes(value) && protectedBusy) return;
    if (value === 'commit') { setTool({ kind: 'commit', container }); return; }
    if (value === 'kill' && !confirmed) { setTool({ kind: 'kill', container }); return; }
    if (value === 'edit') { setDetail(null); setEditingId(container.id); return; }
    if (value === 'delete' || value === 'force-delete') { setOperation(null); await destructive.prepare({ kind: value === 'delete' ? 'container_delete' : 'container_force_delete', ids: [container.id] }, [`${container.name} · ${container.id}`]); return; }
    destructive.setOperation(null);
    const actionName = t({ start: '시작', stop: '중지', restart: '재시작', pause: '일시정지', unpause: '다시 진행', kill: '강제 종료' }[value]);
    await actionQueue.enqueue([container.id], async () => {
      setOperation({ tone: 'accent', message: `${container.name} · ${actionName}…` });
      try {
        const result = await backend('container_action', { id: container.id, action: value });
        updateContainerStatuses([{id:container.id,state:result.state}]);
        setOperation({ tone: value === 'kill' ? 'success' : result.state === 'dead' || (result.state === 'exited' && result.exitCode !== 0) ? 'warning' : 'success', message: value === 'kill' ? t('{action} 완료', { action: actionName }) : result.state === 'exited' && result.exitCode === 0 ? t('명령 실행을 마치고 정상 종료했습니다. 오류가 아닙니다.') : result.state === 'exited' ? t('컨테이너가 오류로 종료되었습니다. 코드 {code}', { code: result.exitCode ?? '?' }) : t('{action} 완료', { action: actionName }) });
      } catch (failure) { setOperation({ tone: 'danger', message: `${actionName}: ${errorMessage(failure)}` }); }
      finally { void refreshDockerChanges(1); }
    });
  };
  const batchAction = async (value: 'start' | 'stop' | 'restart' | 'autostart-enable' | 'autostart-disable') => {
    if (busy || !selection.length || selection.length > 256 || selection.some(container => pending.has(container.id))) return;
    const actionName = t({start:'시작',stop:'중지',restart:'재시작','autostart-enable':'자동 시작 켜기','autostart-disable':'자동 시작 끄기'}[value]);
    destructive.setOperation(null);
    await actionQueue.enqueue(selection.map(container=>container.id), async () => {
    setOperation({tone:'accent',message:t('선택한 컨테이너 {count}개 {action} 중…',{count:selection.length,action:actionName})});
    try {
      const result = await backend('containers_action',{ids:selection.map(container=>container.id),action:value});
      updateContainerStatuses(result.results.filter(item => item.state));
      const failed = result.results.filter(item=>item.outcome==='failed');
      setChecked(previous => { const next = new Set(previous); for (const container of selection) next.delete(container.id); for (const item of failed) next.add(item.id); return next; });
      setOperation({tone:failed.length?'warning':'success',message:t('{action}: 완료 {completed}개 · 대상 아님 {skipped}개 · 실패 {failed}개',{action:actionName,completed:result.results.filter(item=>item.outcome==='completed').length,skipped:result.results.filter(item=>item.outcome==='skipped').length,failed:failed.length}),failures:failed.map(item=>({id:item.id,label:item.name,error:item.error??t('결과를 확인하지 못했습니다.')}))});
    } catch(failure) {setOperation({tone:'danger',message:errorMessage(failure)});}
    finally {void refreshDockerChanges(1);}
    });
  };
  const projectAction = async (project: string, value: 'start' | 'stop' | 'restart') => {
    const members = byProject.get(project);
    if (busy || !members?.length || members.some(container => pending.has(container.id))) return;
    await actionQueue.enqueue(members.map(container=>container.id), async () => {
      setOperation({tone:'accent',message:project + ' · ' + t({start:'시작',stop:'중지',restart:'재시작'}[value]) + '…'});
      try {
        const result: ContainerBatchResult = await backend('container_project_action', {project, action:value});
        updateContainerStatuses(result.results.filter(item => item.state));
        const failed = result.results.filter(item=>item.outcome==='failed');
        setOperation({tone:failed.length?'warning':'success',message:project + ' · ' + t('완료 {completed}개 · 대상 아님 {skipped}개 · 실패 {failed}개',{completed:result.results.filter(item=>item.outcome==='completed').length,skipped:result.results.filter(item=>item.outcome==='skipped').length,failed:failed.length}),failures:failed.map(item=>({id:item.id,label:item.name,error:item.error??t('결과를 확인하지 못했습니다.')}))});
      } catch (failure) {setOperation({tone:'danger',message:errorMessage(failure)});}
      finally {void refreshDockerChanges(1);}
    });
  };
  const openBrowser = async (container: Container) => {
    const port = container.publishedPorts?.find(webPort);
    if (!port) return;
    try { await backend('container_open_port', { id: container.id, privatePort: port.privatePort, publicPort: port.publicPort }); }
    catch (failure) {
      const message = errorMessage(failure);
      setOperation({tone: 'danger', message: message.startsWith('This port is normally used by a database') ? t('이 포트는 HTTP·HTTPS 서비스가 아닙니다. 전용 클라이언트로 연결하세요.') : message.startsWith('No HTTP or HTTPS response was detected') ? t('웹 응답을 확인하지 못했습니다. 서비스 시작 상태와 포트를 확인하세요.') : message});
    }
  };
  const rowCallbacks = useRef({ action, openBrowser }); rowCallbacks.current = { action, openBrowser };
  const selectRow = useCallback((container: Container) => { setCreatedId(null); setDetail({ id: container.id, tab: 'details', sequence: 0 }); }, []);
  const actOnRow = useCallback((container: Container, value: ContainerAction) => void rowCallbacks.current.action(container, value), []);
  const browseRow = useCallback((container: Container) => void rowCallbacks.current.openBrowser(container), []);
  const copyPort = useCallback(async (port: PublishedPort) => {
    try { const address = connectionAddress(port); await navigator.clipboard.writeText(address); setOperation({tone:'success',message:t('연결 주소를 복사했습니다.') + ' ' + address}); }
    catch (failure) { setOperation({tone:'danger',message:errorMessage(failure)}); }
  }, []);
  const clearFilters = () => { setSearch(''); containerRows.clearFilters(); };
  const batchButton = (value: 'start' | 'stop' | 'restart', label: string, icon: IconName, unavailable: boolean) =>
    <button className="icon-button" disabled={busy || selectedPending || selection.length > 256 || unavailable} data-tooltip={t(label)} aria-label={t(label)} onClick={() => void batchAction(value)}><Icon name={icon} size={16} /></button>;
  const groupRow = (project: string, containers: Container[]) => <tr className="group-row"><td colSpan={8}><div className="group-row-controls">
    <button className="group-toggle group-row-label" aria-expanded={!collapsedGroups.has(project)} onClick={() => setCollapsedGroups(previous => { const next = new Set(previous); if (next.has(project)) next.delete(project); else next.add(project); return next; })}><span className={collapsedGroups.has(project) ? 'group-chevron' : 'group-chevron is-open'}><Icon name="chevron" size={13} /></span><span>{project ? formatComposeProject(project) : t('단독 컨테이너')}</span><span className="group-count">{project ? byProject.get(project)?.length ?? 0 : containers.length}</span></button>
    {project && <span className="cell-actions group-actions">
      {projectActions.map(([value, label, icon]) => <button key={value} className="icon-button" disabled={busy || byProject.get(project)?.some(container => pending.has(container.id))} data-tooltip={t(label)} aria-label={project + ' · ' + t(label)} onClick={() => void projectAction(project, value)}><Icon name={icon} size={15} /></button>)}
      <button className="icon-button" data-tooltip={t('로그')} aria-label={project + ' · ' + t('로그')} onClick={() => setLogProject(project)}><Icon name="logs" size={15} /></button>
      <button className="icon-button danger" disabled={protectedBusy} data-tooltip={t('프로젝트 삭제')} aria-label={project + ' · ' + t('프로젝트 삭제')} onClick={() => { setOperation(null); void destructive.prepare({ kind: 'project_down', project, volumes: false }); }}><Icon name="trash" size={15} /></button>
    </span>}
  </div></td></tr>;

  return <><PageHeader title={t('Containers')} />
    <OperationNotice operation={operation} onDismiss={() => setOperation(null)} />
    <OperationNotice operation={destructive.operation} onDismiss={() => destructive.setOperation(null)} />
    {pending.size > 0 && <p className="muted" role="status">{t('진행 중 {running}개 · 대기 {queued}개', { running: [...pending.values()].filter(state => state === 'running').length, queued: [...pending.values()].filter(state => state === 'queued').length })}</p>}
    <EngineGate {...props}>
      <ContainerUsage containers={query.data ?? []} metrics={metrics} />
      <div className="toolbar">
        <SearchInput value={search} onChange={setSearch} placeholder={t('이름, 이미지, 프로젝트 검색…')} />
        <TableFilters controls={containerRows} labels={{ 2: t('상태') }} />
        {hasCompose && <label className="checkbox-control"><input type="checkbox" checked={grouped} onChange={event => setGrouped(event.target.checked)} />{t('Compose 그룹')}</label>}
        <button className="button subtle" disabled={busy || query.loading || !stopped.length} onClick={() => setChecked(new Set(stopped.map(container => container.id)))}>{t('중지된 컨테이너 선택')}</button>
      </div>
      {query.error && <ErrorNotice message={query.error} onRetry={() => void query.reload()} />}
      {query.loading && !query.data ? <StatePanel busy title={t('컨테이너 조회 중')} />
        : query.data?.length === 0 ? <StatePanel icon="containers" title={t('컨테이너가 없습니다')} />
        : query.data && matches.length === 0 ? <StatePanel icon="search" title={t('검색 결과가 없습니다')}><button className="button" onClick={clearFilters}>{t('필터 초기화')}</button></StatePanel>
        : query.data && <div className={`container-list${query.loading ? ' refreshing' : ''}`}>
          <div className="table-wrap"><ResizableTable storageKey="containers" controls={containerRows} columnSpecs={columnSpecs} className="container-table">
            <thead><tr>
              <th><input type="checkbox" aria-label={t('검색 결과의 컨테이너 모두 선택')} checked={filtered.length > 0 && filtered.every(container => checked.has(container.id))} ref={element => { if (element) element.indeterminate = selection.length > 0 && selection.length < filtered.length; }} disabled={busy || query.loading || filtered.length === 0} onChange={event => setChecked(event.target.checked ? new Set(filtered.map(container => container.id)) : new Set())} /></th>
              {[['name', t('이름')], ['status', t('상태')], ['image', t('Image')], ['ports', t('포트')], ['cpu', 'CPU'], ['memory', t('메모리')]].map(([id, label]) => <th key={id}>{label}</th>)}
              <th aria-label={t('작업')} />
            </tr></thead>
            <tbody>{groups.map(([project, containers]) => <Fragment key={project}>
              {grouped && hasCompose && groupRow(project, containers)}
              {(!grouped || !hasCompose || !collapsedGroups.has(project)) && containers.map(container => <ContainerRow key={container.id} container={container} imageName={imageNames.get(container.image) ?? container.image} metric={metricsById.get(container.id)} checked={checked.has(container.id)} onCheck={toggleChecked} selected={selectedId === container.id || createdId === container.id} busy={busy || pending.has(container.id)} protectedBusy={protectedBusy} pending={pending.get(container.id)} onSelect={selectRow} onBrowser={browseRow} onCopyPort={copyPort} onAction={actOnRow} />)}
            </Fragment>)}</tbody>
          </ResizableTable></div>
          <Pagination page={currentPage} count={filtered.length} onPage={setTablePage} />
          {selection.length > 0 && <div className="selection-bar" role="group" aria-label={t('선택한 컨테이너 작업')}>
            <span>{t('{count}개 선택', { count: selection.length })}</span>
            {batchButton('start', '시작', 'play', activeSelection === selection.length)}
            {batchButton('stop', '중지', 'stop', activeSelection === 0)}
            {batchButton('restart', '재시작', 'refresh', activeSelection === 0)}
            <button className="button small subtle" disabled={busy || selectedPending || selection.length > 256} data-tooltip={t('엔진이 시작되면 선택한 컨테이너를 실행합니다. 종료 시에도 다시 시작합니다.')} onClick={() => void batchAction('autostart-enable')}>{t('자동 시작 켜기')}</button>
            <button className="button small subtle" disabled={busy || selectedPending || selection.length > 256} onClick={() => void batchAction('autostart-disable')}>{t('자동 시작 끄기')}</button>
            <button className="icon-button danger" disabled={protectedBusy || selection.length > 100} data-tooltip={t('선택 삭제…')} aria-label={t('선택 삭제…')} onClick={() => { setOperation(null); void destructive.prepare({ kind: 'container_delete', ids: selection.map(container => container.id) }, selection.map(container => `${container.name} · ${container.id}`)); }}><Icon name="trash" size={16} /></button>
            <button className="icon-button" disabled={busy} data-tooltip={t('선택 해제')} aria-label={t('선택 해제')} onClick={() => setChecked(new Set())}><Icon name="close" size={16} /></button>
            {selection.length > 256 && <span className="danger">{t('한 번에 최대 256개까지 선택하세요.')}</span>}
          </div>}
          {selected && detail && <ContainerDetail key={`${selected.id}:${detail.sequence}`} container={selected} imageName={imageNames.get(selected.image) ?? selected.image} revision={query.revision} active={props.active !== false} streamsPaused={props.streamsPaused} initialTab={detail.tab} busy={busy} protectedBusy={protectedBusy} pending={pending.has(selected.id)} onAction={actOnRow} onClose={() => setDetail(null)} />}
        </div>}
    </EngineGate>
    {destructive.dialog}
    {tool?.kind === 'commit' && <CommitDialog container={tool.container} onClose={() => setTool(null)} onComplete={message => { setTool(null); setOperation({ tone: 'success', message }); }} />}
    {tool?.kind === 'kill' && <KillDialog container={tool.container} onClose={() => setTool(null)} onConfirm={() => { const target = tool.container; setTool(null); void action(target, 'kill', true); }} />}
    {logProject && <ProjectLogsDialog project={logProject} onClose={() => setLogProject(null)} />}
    {editingId && <Suspense fallback={null}><ContainerEdit key={editingId} id={editingId} active={props.active !== false} blocked={!!props.mutationBlocked} onBusy={editBusyChanged} onClose={() => setEditingId(null)} onComplete={result => { setEditingId(null); setCreatedId(result.id); setOperation({ tone: result.retainedContainer ? 'warning' : 'success', message: t(result.message) }); }} /></Suspense>}
  </>;
}
