import { ProgramVersion } from '../ProgramVersion';
import { Fragment,lazy,Suspense,useCallback,useEffect,useMemo,useRef,useState } from 'react';
import { createPortal } from 'react-dom';
import { EngineGate,type ContainerOpenRequest,type ContainerShowRequest,type EngineProps } from '../App';
import { ContainerDialog } from '../ContainerDialog';
import { ContainerStats } from '../ContainerStats';
import { CommitDialog,ContainerChanges,ContainerProcesses,KillDialog,ProjectLogsDialog } from '../ContainerTools';
import { ContainerUsage,metricText } from '../ContainerUsage';
import { ResizableTable,type ResizableColumn } from '../ResizableColumns';
import { TableFilters,useTableRows } from '../TableRows';
import { OperationNotice,useDestructiveAction,type Operation } from '../actions';
import { backend,refreshDockerChanges,updateContainerStatuses,useBackendQuery,useContainerMetrics,type Container,type ContainerMetric,type ContainerBatchResult } from '../api';
import { createContainerActionQueue } from '../container-action-queue';
import { groupVisibleContainers, indexContainers } from '../container-index';
import { errorMessage,ErrorNotice,formatComposeProject,Icon,PageHeader,Pagination,SearchInput,StatePanel,StatusBadge } from '../components';
import { connectionAddress,portAddress,portScope,unpublishedPorts,webPort } from '../containerPorts';
import { getLocale,t } from '../i18n';
const Logs = lazy(() => import('../ContainerLogs'));
const ContainerEdit = lazy(() => import('../ContainerEdit'));
const ContainerInspect = lazy(() => import('../ContainerInspect').then(module => ({ default: module.ContainerInspect })));
const ContainerFiles = lazy(() => import('../ContainerFiles').then(module => ({ default: module.ContainerFiles })));
const ContainerTerminal = lazy(() => import('../ContainerTerminal').then(module => ({ default: module.ContainerTerminal })));

type ContainerAction = 'start' | 'stop' | 'restart' | 'pause' | 'unpause' | 'kill' | 'commit' | 'edit' | 'delete' | 'force-delete';
const detailTabs = ['details', 'logs', 'inspect', 'files', 'terminal', 'processes', 'changes'] as const;
type DetailTab = typeof detailTabs[number];

function ContainerMenu({ container, busy, protectedBusy, onAction, onBrowser }: { container: Container; busy: boolean; protectedBusy: boolean; onAction: (action: ContainerAction) => void; onBrowser: () => void }) {
  const [position,setPosition]=useState<{top:number;left:number}|null>(null);
  const button=useRef<HTMLButtonElement>(null),menu=useRef<HTMLDivElement>(null);
  useEffect(()=>{
    if(!position)return;menu.current?.querySelector<HTMLButtonElement>('button:not(:disabled)')?.focus();
    const outside=(event:PointerEvent)=>{if(!menu.current?.contains(event.target as Node)&&!button.current?.contains(event.target as Node))setPosition(null);};
    const key=(event:KeyboardEvent)=>{if(event.key==='Escape'){setPosition(null);button.current?.focus();}if(event.key==='Tab')setPosition(null);if(event.key==='ArrowDown'||event.key==='ArrowUp'){const items=[...menu.current!.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')];event.preventDefault();items[(items.indexOf(document.activeElement as HTMLButtonElement)+(event.key==='ArrowDown'?1:-1)+items.length)%items.length]?.focus();}};
    const close=()=>setPosition(null);window.addEventListener('pointerdown',outside);window.addEventListener('keydown',key);window.addEventListener('resize',close);return()=>{window.removeEventListener('pointerdown',outside);window.removeEventListener('keydown',key);window.removeEventListener('resize',close);};
  },[position]);
  const running=['running','paused','restarting'].includes(container.state);
  const act=(action:ContainerAction)=>{setPosition(null);onAction(action);};
  return <span className="row-menu"><button ref={button} className="icon-button" data-tooltip={t("컨테이너 작업")} aria-label={container.name+' · '+t('작업')} aria-haspopup="menu" aria-expanded={!!position} disabled={busy} onClick={()=>{if(position){setPosition(null);return;}const r=button.current!.getBoundingClientRect();setPosition({top:Math.max(8,Math.min(r.bottom+5,innerHeight-378)),left:Math.max(8,r.right-174)});}}><Icon name="more"/></button>{position&&createPortal(<div ref={menu} className="action-menu container-action-menu" role="menu" style={position}><button role="menuitem" disabled={running} onClick={()=>act('start')}><Icon name="play" size={15}/>{t("시작")}</button><button role="menuitem" disabled={!running} onClick={()=>act('stop')}><Icon name="stop" size={15}/>{t("중지")}</button><button role="menuitem" disabled={!running} onClick={()=>act('restart')}><Icon name="refresh" size={15}/>{t("재시작")}</button><button role="menuitem" disabled={container.state!=='running'||!container.publishedPorts?.some(webPort)} data-tooltip={container.publishedPorts?.some(webPort) ? t("HTTP·HTTPS 서비스 열기") : t("데이터베이스 포트는 전용 클라이언트로 연결하세요.")} onClick={()=>{setPosition(null);onBrowser();}}><Icon name="arrow" size={15}/>{t("브라우저에서 열기")}</button><button role="menuitem" disabled={container.state!=='running'&&container.state!=='paused'} onClick={()=>act(container.state==='paused'?'unpause':'pause')}><Icon name={container.state==='paused'?'play':'stop'} size={15}/>{container.state==='paused'?t("다시 진행"):t("일시정지")}</button><button role="menuitem" disabled={protectedBusy} onClick={()=>act('commit')}><Icon name="images" size={15}/>{t("이미지로 저장…")}</button><button role="menuitem" disabled={protectedBusy} onClick={()=>act('edit')}><Icon name="settings" size={15}/>{t("수정…")}</button><div className="menu-divider"/><button role="menuitem" className="danger" disabled={!running} onClick={()=>act('kill')}><Icon name="stop" size={15}/>{t("강제 종료…")}</button><button role="menuitem" className="danger" disabled={protectedBusy} onClick={()=>act(running?'force-delete':'delete')}><Icon name="trash" size={15}/>{running?t("강제 삭제…"):t("삭제…")}</button></div>,document.body)}</span>;
}

function detailStatus(container: Container): string {
  const exit = /^Exited \(([-0-9]+)\)/.exec(container.status);
  if (container.state === 'exited' && exit) return Number(exit[1]) === 0 ? t('정상 종료 (코드 0)') : t('오류 종료 (코드 {code})', { code: exit[1] });
  return t(({ running: '실행 중', paused: '일시정지됨', restarting: '재시작 중', created: '생성됨', exited: '중지됨', dead: '오류 종료' } as Record<string,string>)[container.state] ?? container.state);
}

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
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [createdId, setCreatedId] = useState<string | null>(null);
  const focusCreated = useRef(false);
  const columnSpecs: ResizableColumn[] = [
    {id:'select',width:44,minWidth:44,maxWidth:44},
    {id:'name',width:210,minWidth:100,maxWidth:720}, {id:'status',width:110,minWidth:92,maxWidth:300},
    {id:'image',width:240,minWidth:95,maxWidth:900}, {id:'ports',width:250,minWidth:118,maxWidth:800},
    {id:'cpu',width:90,minWidth:68,maxWidth:250}, {id:'memory',width:125,minWidth:90,maxWidth:350},
    {id:'actions',width:84,minWidth:84,maxWidth:84},
  ];
  const [detailTab, updateDetailTab] = useState<DetailTab>('details');
  const [visitedDetailTabs, setVisitedDetailTabs] = useState(1);
  const setDetailTab = useCallback((tab: DetailTab) => {
    setVisitedDetailTabs(previous => previous | (1 << detailTabs.indexOf(tab)));
    updateDetailTab(tab);
  }, []);
  const [inspectFocus, setInspectFocus] = useState('전체');
  const metrics = useContainerMetrics(props.active !== false);
  const metricsById = new Map(metrics.data?.samples.map(sample => [sample.id, sample]) ?? []);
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
    setSearch(''); containerRows.clearFilters(); setSelectedId(null); setCreatedId(props.openRequest.id); focusCreated.current = true; setTablePage(Math.max(0, Math.floor((query.data?.findIndex(row => row.id === props.openRequest!.id) ?? 0) / 50)));
    setOperation({ tone: props.openRequest.started ? 'success' : 'danger', message: props.openRequest.started ? props.openRequest.name + ' · ' + t('컨테이너를 생성했습니다.') : props.openRequest.message });
  }, [props.openRequest?.sequence]);
  useEffect(() => {
    if (!props.showRequest) return;
    setCreatedId(null); setSelectedId(props.showRequest.id); setVisitedDetailTabs(1); setDetailTab(props.showRequest.tab);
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
  const containerRows = useTableRows(matches, [null, { value: container => container.name }, { value: container => container.state, enum: true, label: state => t(({ running: '실행 중', paused: '일시정지됨', restarting: '재시작 중', created: '생성됨', exited: '중지됨', dead: '오류 종료' } as Record<string, string>)[state] ?? state) }, { value: container => imageNames.get(container.image) ?? container.image }, { value: container => container.ports }, { value: container => metricsById.get(container.id)?.cpuPercent }, { value: container => metricsById.get(container.id)?.memoryUsageBytes }, null]);
  const filtered = containerRows.rows;
  const selection = filtered.filter(container => checked.has(container.id));
  const stopped = filtered.filter(container => ['exited', 'created', 'dead'].includes(container.state)).slice(0, 100);
  const selectedPending = selection.some(container => pending.has(container.id));
  const activeSelection = selection.filter(container => ['running','paused','restarting'].includes(container.state)).length;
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
    if (value === 'edit') { setSelectedId(null); setEditingId(container.id); return; }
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
  const selectRow = useCallback((container: Container) => { setCreatedId(null); setSelectedId(container.id); setVisitedDetailTabs(1); setDetailTab('details'); }, [setDetailTab]);
  const actOnRow = useCallback((container: Container, value: ContainerAction) => void rowCallbacks.current.action(container, value), []);
  const browseRow = useCallback((container: Container) => void rowCallbacks.current.openBrowser(container), []);
  const copyPort = useCallback(async (port: NonNullable<Container['publishedPorts']>[number]) => {
    try { const address = connectionAddress(port); await navigator.clipboard.writeText(address); setOperation({tone:'success',message:t('연결 주소를 복사했습니다.') + ' ' + address}); }
    catch (failure) { setOperation({tone:'danger',message:errorMessage(failure)}); }
  }, []);
  return <><PageHeader title={t("Containers")}></PageHeader><OperationNotice operation={operation} onDismiss={() => setOperation(null)} /><OperationNotice operation={destructive.operation} onDismiss={() => destructive.setOperation(null)} />{pending.size > 0 && <p className="muted" role="status">{t("진행 중 {running}개 · 대기 {queued}개", {running:[...pending.values()].filter(state=>state==='running').length,queued:[...pending.values()].filter(state=>state==='queued').length})}</p>}<EngineGate {...props}><ContainerUsage containers={query.data ?? []} metrics={metrics} /><div className="toolbar"><SearchInput value={search} onChange={setSearch} placeholder={t("이름, 이미지, 프로젝트 검색…")} /><TableFilters controls={containerRows} labels={{2:t("상태")}} />{hasCompose && <label className="checkbox-control"><input type="checkbox" checked={grouped} onChange={event => setGrouped(event.target.checked)} />{t("Compose 그룹")}</label>}<button className="button small" disabled={busy || query.loading || !stopped.length} onClick={() => setChecked(new Set(stopped.map(container => container.id)))}>{t('중지된 컨테이너 선택')}</button></div>{selection.length > 0 && <div className="toolbar" role="group" aria-label={t('선택한 컨테이너 작업')}><span className="muted">{t('{count}개 선택',{count:selection.length})}</span><button className="button small" disabled={busy || selectedPending || selection.length>256 || activeSelection===selection.length} onClick={()=>void batchAction('start')}><Icon name="play" size={15}/>{t('시작')}</button><button className="button small" disabled={busy || selectedPending || selection.length>256 || activeSelection===0} onClick={()=>void batchAction('stop')}><Icon name="stop" size={15}/>{t('중지')}</button><button className="button small" disabled={busy || selectedPending || selection.length>256 || activeSelection===0} onClick={()=>void batchAction('restart')}><Icon name="refresh" size={15}/>{t('재시작')}</button><button className="button small" disabled={busy || selectedPending || selection.length>256} data-tooltip={t("엔진이 시작되면 선택한 컨테이너를 실행합니다. 종료 시에도 다시 시작합니다.")} onClick={()=>void batchAction('autostart-enable')}>{t("자동 시작 켜기")}</button><button className="button small" disabled={busy || selectedPending || selection.length>256} onClick={()=>void batchAction('autostart-disable')}>{t("자동 시작 끄기")}</button><button className="button small danger-button" disabled={protectedBusy || selection.length>100} onClick={()=>{setOperation(null);void destructive.prepare({kind:'container_delete',ids:selection.map(container=>container.id)},selection.map(container=>`${container.name} · ${container.id}`));}}>{t("선택 삭제…")}</button><button className="button small" disabled={busy} onClick={()=>setChecked(new Set())}>{t('선택 해제')}</button>{selection.length>256 && <span className="dialog-error">{t('한 번에 최대 256개까지 선택하세요.')}</span>}</div>}{query.error && <ErrorNotice message={query.error} onRetry={() => void query.reload()} />}{query.loading && !query.data ? <StatePanel busy title={t("컨테이너 조회 중")} /> : query.data?.length === 0 ? <StatePanel icon="containers" title={t("컨테이너가 없습니다")} description={t("연결된 Docker Engine에 컨테이너가 없습니다.")} /> : query.data && matches.length === 0 ? <StatePanel icon="search" title={t("검색 결과가 없습니다")} description={t("검색어나 상태 필터를 변경해 보세요.")}><button className="button" onClick={() => { setSearch(''); containerRows.clearFilters(); }}>{t("필터 초기화")}</button></StatePanel> : query.data && <><div className="section-heading"><span className="muted small-text">{t('{count}개 컨테이너', { count: filtered.length.toLocaleString(getLocale()) })}</span>{query.loading && <span className="muted small-text">{t("목록 갱신 중…")}</span>}</div><div className="container-list"><div className="table-wrap"><ResizableTable storageKey="containers" controls={containerRows} columnSpecs={columnSpecs} className="container-table"><thead><tr><th><input type="checkbox" aria-label={t('검색 결과의 컨테이너 모두 선택')} checked={filtered.length>0 && filtered.every(container=>checked.has(container.id))} ref={element=>{if(element)element.indeterminate=selection.length>0&&selection.length<filtered.length;}} disabled={busy || query.loading || filtered.length===0} onChange={event=>setChecked(event.target.checked?new Set(filtered.map(container=>container.id)):new Set())}/></th>{[{id:'name',label:t('이름')},{id:'status',label:t('상태')},{id:'image',label:t('Image')},{id:'ports',label:t('포트')},{id:'cpu',label:'CPU'},{id:'memory',label:t('메모리')}].map(column => <th key={column.id}>{column.label}</th>)}<th aria-label={t('작업')}/></tr></thead><tbody>{groups.map(([project, containers]) => <Fragment key={project}>{grouped && hasCompose && <tr className="group-row"><td colSpan={8}><div className="group-row-controls"><button className="group-toggle group-row-label" aria-expanded={!collapsedGroups.has(project)} onClick={() => setCollapsedGroups(previous => { const next = new Set(previous); if (next.has(project)) next.delete(project); else next.add(project); return next; })}><span className={collapsedGroups.has(project) ? 'group-chevron' : 'group-chevron is-open'}><Icon name="arrow" size={13} /></span><Icon name="containers" size={13} /><span>{project ? 'Compose · ' + formatComposeProject(project) : t("단독 컨테이너")}</span><span className="group-count">{project ? byProject.get(project)?.length ?? 0 : containers.length}</span></button>{project && <span className="cell-actions">{(['start','stop','restart'] as const).map(value=><button key={value} className="button small" disabled={busy || byProject.get(project)?.some(container=>pending.has(container.id))} aria-label={project + ' · ' + t({start:'시작',stop:'중지',restart:'재시작'}[value])} onClick={()=>void projectAction(project,value)}>{t({start:'시작',stop:'중지',restart:'재시작'}[value])}</button>)}<button className="button small" aria-label={project + ' · ' + t('로그')} onClick={() => setLogProject(project)}>{t('로그')}</button><button className="button small danger-button" disabled={protectedBusy} aria-label={project + ' · ' + t('프로젝트 삭제')} onClick={() => { setOperation(null); void destructive.prepare({ kind: 'project_down', project, volumes: false }); }}>{t('삭제…')}</button></span>}</div></td></tr>}{(!grouped || !hasCompose || !collapsedGroups.has(project)) && containers.map(container => <ContainerRows key={container.id} language={props.language} container={container} imageName={imageNames.get(container.image) ?? container.image} metric={metricsById.get(container.id)} checked={checked.has(container.id)} onCheck={toggleChecked} selected={selectedId === container.id || createdId === container.id} busy={busy || pending.has(container.id)} protectedBusy={protectedBusy} pending={pending.get(container.id)} onSelect={selectRow} onBrowser={browseRow} onCopyPort={copyPort} onAction={actOnRow} />)}</Fragment>)}</tbody></ResizableTable></div><Pagination page={currentPage} count={filtered.length} onPage={setTablePage} />{selected && <ContainerDialog key={selected.id} title={selected.name} active={props.active !== false} onClose={() => setSelectedId(null)}><div className="detail-tabs"><div className="segmented"><button className={detailTab === 'details' ? 'active' : ''} aria-pressed={detailTab === 'details'} onClick={() => setDetailTab('details')}>{t('Details')}</button><button className={detailTab === 'logs' ? 'active' : ''} aria-pressed={detailTab === 'logs'} onClick={() => setDetailTab('logs')}>{t("Logs")}</button><button className={detailTab === 'inspect' ? 'active' : ''} aria-pressed={detailTab === 'inspect'} onClick={() => { setInspectFocus('전체'); setDetailTab('inspect'); }}>{t("Inspect")}</button><button onClick={() => { setInspectFocus('Mounts'); setDetailTab('inspect'); }}>{t("Mounts")}</button><button className={detailTab === 'terminal' ? 'active' : ''} aria-pressed={detailTab === 'terminal'} onClick={() => setDetailTab('terminal')}>{t("Terminal")}</button><button className={detailTab === 'files' ? 'active' : ''} aria-pressed={detailTab === 'files'} onClick={() => setDetailTab('files')}>{t("Files")}</button><button className={detailTab === 'processes' ? 'active' : ''} aria-pressed={detailTab === 'processes'} onClick={() => setDetailTab('processes')}>{t('프로세스')}</button><button className={detailTab === 'changes' ? 'active' : ''} aria-pressed={detailTab === 'changes'} onClick={() => setDetailTab('changes')}>{t('바뀐 파일')}</button></div></div><div className="detail-pane" hidden={detailTab !== 'inspect'}>{(visitedDetailTabs & 4) !== 0 && <Suspense fallback={<p className="loading-line" role="status">{t('화면을 여는 중…')}</p>}><ContainerInspect key={selected.id} container={selected} revision={query.revision} active={detailTab === 'inspect' && props.active !== false} focusSection={inspectFocus} /></Suspense>}</div><div className="detail-pane" hidden={detailTab !== 'files'}>{(visitedDetailTabs & 8) !== 0 && <Suspense fallback={<p className="loading-line" role="status">{t('화면을 여는 중…')}</p>}><ContainerFiles key={selected.id} container={selected} revision={query.revision} active={detailTab === 'files' && props.active !== false} /></Suspense>}</div><div className="detail-pane" hidden={detailTab !== 'terminal'}>{(visitedDetailTabs & 16) !== 0 && <Suspense fallback={<p className="loading-line" role="status">{t('화면을 여는 중…')}</p>}><ContainerTerminal key={selected.id} container={selected} active={detailTab === 'terminal' && props.active !== false && !props.streamsPaused} /></Suspense>}</div><div className="detail-pane log-pane" hidden={detailTab !== 'logs'}>{(visitedDetailTabs & 2) !== 0 && <Suspense fallback={<p className="loading-line" role="status">{t('화면을 여는 중…')}</p>}><Logs key={selected.id} container={selected} revision={query.revision} active={detailTab === 'logs' && props.active !== false && !props.streamsPaused}/></Suspense>}</div><div className="detail-pane detail-content" hidden={detailTab !== 'processes'}>{(visitedDetailTabs & 32) !== 0 && <ContainerProcesses key={selected.id} container={selected} active={detailTab === 'processes' && props.active !== false} />}</div><div className="detail-pane detail-content" hidden={detailTab !== 'changes'}>{(visitedDetailTabs & 64) !== 0 && <ContainerChanges key={selected.id} container={selected} active={detailTab === 'changes' && props.active !== false} />}</div><div className="detail-pane detail-content" hidden={detailTab !== 'details'}><dl className="detail-meta"><dt>{t("상태")}</dt><dd >{detailStatus(selected)}</dd><dt>ID</dt><dd className="mono">{selected.id}</dd><dt>{t("이미지")}</dt><dd >{imageNames.get(selected.image) ?? selected.image}</dd><dt>{t("포트")}</dt><dd>{selected.publishedPorts?.length || unpublishedPorts(selected).length ? <ul className="port-list">{selected.publishedPorts?.map(port => <li key={`${port.ip}:${port.publicPort}/${port.protocol}`}><span className="mono">{portAddress(port)} → {port.privatePort}/{port.protocol}</span><span className="muted">{t(portScope(port))}</span></li>)}{unpublishedPorts(selected).map(port => <li key={port}><span className="mono">{port}</span><span className="muted">{t('내 PC에 연결되지 않음 (같은 네트워크의 컨테이너만 접속)')}</span></li>)}</ul> : t("없음")}</dd>{selected.composeProject && <><dt>Compose</dt><dd>{selected.composeProject}</dd></>}</dl>{selected.state === 'running' && <ProgramVersion key={selected.id} id={selected.id} disabled={busy || pending.has(selected.id)} />}<ContainerStats container={selected} active={detailTab === 'details' && props.active !== false} embedded /><div className="detail-actions"><button className="button" disabled={protectedBusy} onClick={() => void action(selected, 'edit')}><Icon name="settings" size={15} />{t("수정…")}</button>{['exited', 'created'].includes(selected.state) && <button className="button" disabled={busy || pending.has(selected.id)} onClick={() => void action(selected, 'start')}><Icon name="play" size={15} />{t("시작")}</button>}{selected.state === 'running' && <><button className="button" disabled={busy || pending.has(selected.id)} onClick={() => void action(selected, 'stop')}><Icon name="stop" size={15} />{t("중지")}</button><button className="button" disabled={busy || pending.has(selected.id)} onClick={() => void action(selected, 'restart')}><Icon name="refresh" size={15} />{t("재시작")}</button></>}<button className="button" disabled={protectedBusy} onClick={() => void action(selected, 'commit')}><Icon name="images" size={15} />{t("이미지로 저장…")}</button><button className="button danger-button" disabled={protectedBusy} onClick={() => void action(selected, ['running', 'paused', 'restarting'].includes(selected.state) ? 'force-delete' : 'delete')}><Icon name="trash" size={15} />{['running', 'paused', 'restarting'].includes(selected.state) ? t("강제 삭제…") : t("삭제…")}</button></div></div></ContainerDialog>}</div></>}</EngineGate>{destructive.dialog}{tool?.kind === 'commit' && <CommitDialog container={tool.container} onClose={() => setTool(null)} onComplete={message => { setTool(null); setOperation({ tone: 'success', message }); }} />}{tool?.kind === 'kill' && <KillDialog container={tool.container} onClose={() => setTool(null)} onConfirm={() => { const target = tool.container; setTool(null); void action(target, 'kill', true); }} />}{logProject && <ProjectLogsDialog project={logProject} onClose={() => setLogProject(null)} />}{editingId && <Suspense fallback={null}><ContainerEdit key={editingId} id={editingId} active={props.active !== false} blocked={!!props.mutationBlocked} onBusy={editBusyChanged} onClose={() => setEditingId(null)} onComplete={result => { setEditingId(null); setCreatedId(result.id); setOperation({ tone: result.retainedContainer ? 'warning' : 'success', message: t(result.message) }); }} /></Suspense>}</>;
}

const ContainerRows = (function ContainerRows({ container, imageName, metric, checked, onCheck, selected, busy, protectedBusy, pending, onSelect, onAction, onBrowser, onCopyPort }: { language?: 'ko' | 'en'; container: Container; imageName: string; metric?: ContainerMetric; checked: boolean; onCheck: (id: string) => void; selected: boolean; busy: boolean; protectedBusy: boolean; pending?: 'queued' | 'running'; onSelect: (container: Container) => void; onAction: (container: Container, action: ContainerAction) => void; onBrowser: (container: Container) => void; onCopyPort: (port: NonNullable<Container['publishedPorts']>[number]) => void }) {
  const running = container.state === 'running';
  const stopped = ['exited', 'created'].includes(container.state);
  const active = ['running', 'paused', 'restarting'].includes(container.state);
  return <tr data-container-id={container.id} className={selected || checked ? 'selected' : ''}><td><input type="checkbox" checked={checked} disabled={busy} aria-label={t('{p1} 선택',{p1:container.name})} onChange={()=>onCheck(container.id)}/></td><td><button className="name-button" data-tooltip={container.name} onClick={() => onSelect(container)}>{container.name}</button></td><td ><StatusBadge tone={running ? 'success' : stopped ? 'muted' : 'warning'}>{running ? t("Running") : stopped ? t("Stopped") : container.state}</StatusBadge>{pending && <span className="cell-subtext" role="status">{t(pending==='running'?'작업 중':'대기 중')}</span>}</td><td ><span>{imageName}</span></td><td className="mono" >{container.publishedPorts?.length ? <span className="port-endpoints">{container.publishedPorts.map(port => <button key={port.privatePort + ':' + port.publicPort + ':' + port.protocol + ':' + port.ip} className="inline-link port-endpoint" disabled={busy} onClick={() => onCopyPort(port)} data-tooltip={t('연결 주소 복사') + ': ' + connectionAddress(port)} aria-label={t('연결 주소 복사') + ': ' + connectionAddress(port)}>{portAddress(port) + ' → ' + port.privatePort + '/' + port.protocol}</button>)}</span> : container.ports || t("없음")}</td><td >{metricText(metric, active).cpu}</td><td >{metricText(metric, active).memory}{metricText(metric, active).memoryPercent && <span className="cell-subtext">{metricText(metric, active).memoryPercent}</span>}</td><td className="cell-actions"><button className="icon-button" disabled={busy || (!running && !stopped && container.state !== 'paused')} data-tooltip={running ? t("중지") : container.state === 'paused' ? t("다시 진행") : t("시작")} aria-label={`${container.name} ${running ? '중지' : container.state === 'paused' ? '다시 진행' : '시작'}`} onClick={() => onAction(container, running ? 'stop' : container.state === 'paused' ? 'unpause' : 'start')}><Icon name={running ? 'stop' : 'play'} size={16} /></button><ContainerMenu container={container} busy={busy} protectedBusy={protectedBusy} onAction={action => onAction(container, action)} onBrowser={() => onBrowser(container)} /></td></tr>;
});
