import { ProgramVersion } from './ProgramVersion';
import type { ReactNode } from 'react';
import { ResizableTable } from './ResizableColumns';
import { useTableRows } from './TableRows';
import { ConfirmDialog, Icon, formatComposeProject } from './components';
import { t } from './i18n';
import type { ComposePreview, ComposeService, useComposeImport } from './ComposeImport';

function ports(service: ComposeService) {
  return service.ports?.map(port => `${port.host_ip ? `${port.host_ip}:` : ''}${port.published || t('자동')} → ${port.target}/${port.protocol || 'tcp'}`).join(', ') || t('없음');
}
function ComposeSummary({ preview }: { preview: ComposePreview }) {
  const services = useTableRows(preview.services, [{ value: service => service.name }, { value: service => service.build?.contextPath }, { value: ports }, { value: service => service.volumes?.map(volume => volume.target).join(', ') }]);
  const resourceNames = (resources: ComposePreview['resources']) => resources.map(resource =>
    `${resource.kind === 'volumes' ? t('볼륨') : t('네트워크')} ${resource.name}`).join(' · ');
  const newResources = preview.resources.filter(resource => resource.reuse === false);
  const reusedResources = preview.resources.filter(resource => resource.reuse);
  return <div className="compose-summary">
    <dl className="detail-grid compose-details"><dt>{t("선택 파일")}</dt><dd className="mono">{preview.path}</dd><dt>{t("프로젝트")}</dt><dd>{formatComposeProject(preview.project)}<details className="project-identity"><summary>{t('내부 프로젝트 이름')}</summary><code>{preview.project}</code></details></dd><dt>{t("대상 엔진")}</dt><dd className="mono">{preview.engineId}</dd></dl>
    <div className="table-wrap">
      <ResizableTable storageKey="compose-services" controls={services} widths={[300, 260, 180, 300]}>
        <thead><tr>
          <th>{t("서비스 / 이미지")}</th>
          <th>{t("빌드 폴더")}</th>
          <th style={{ minWidth: 140 }}>{t("공개 포트")}</th>
          <th>{t("볼륨 연결")}</th>
        </tr></thead>
        <tbody>{services.rows.map(service => <tr key={service.name}>
          <td>
            <strong>{service.name}</strong>
            <div className="mono">{service.image}</div>
            {service.environmentKeys.length > 0 && <div className="usage-note">{t("환경 변수") + " "}{service.environmentKeys.length}{t("개")}</div>}
          </td>
          <td className="mono">{service.build
            ? <><div>{service.build.contextPath}</div><div className="usage-note">{service.build.dockerfile}</div></>
            : t("빌드 없음")}</td>
          <td className="mono">{service.networkMode === 'host' ? t("WSL 호스트 네트워크") : ports(service)}</td>
          <td className="mono">{service.volumes?.map(volume => `${volume.source || volume.type} → ${volume.target}${volume.read_only ? ` (${t('읽기 전용')})` : ''}`).join(', ') || t("없음")}</td>
        </tr>)}</tbody>
      </ResizableTable>
    </div>
    {newResources.length > 0 && <p className="usage-note">{t("새 리소스:") + " "}{resourceNames(newResources)}</p>}
    {reusedResources.length > 0 && <p className="usage-note">{t("재사용 리소스:") + " "}{resourceNames(reusedResources)}</p>}
    {preview.warnings.map(warning => <p className="usage-note" key={warning}>{t(warning)}</p>)}
  </div>;
}

export function ComposeImportPanel({ compose, connected, blocked = false, children }: { compose: ReturnType<typeof useComposeImport>; connected: boolean; blocked?: boolean; children?: ReactNode }) {
  const disabled = !connected || blocked || compose.busy;
  const needsImages = compose.missingImages.length > 0;
  const buildActions = compose.preview?.hasBuild && compose.job?.state !== 'running' && <>
    <button className="button" disabled={disabled} onClick={() => void compose.build()}>{compose.job ? t('다시 빌드') : t('Compose 빌드')}</button>
    <button className="button primary" disabled={disabled} onClick={() => void compose.build(true)}>{compose.job ? t('다시 빌드 후 시작') : t('빌드 후 시작')}</button>
  </>;
  const canRun = compose.preview &&
    (!compose.preview.hasBuild || (compose.job && (compose.job.operation !== 'build' || compose.job.state === 'completed')));
  const reviewRun = canRun && !needsImages && <button className="button primary" disabled={disabled} onClick={() => void compose.prepareRun()}><Icon name="play" size={16} />{t("실행 미리보기")}</button>;
  const environmentFile = <div className="toolbar compose-environment">
    <button type="button" className="button" disabled={disabled} onClick={() => void compose.chooseEnvironment()}>{t(compose.environmentPath ? "환경 파일 바꾸기" : "환경 파일 선택")}</button>
    {compose.environmentPath && <span className="mono">{compose.environmentPath}</span>}
    {compose.preview && compose.requiredVariables.length > 0 &&
      <button className="button" disabled={disabled} onClick={compose.editValues}>{t("환경 값 다시 입력")}</button>}
  </div>;
  return <section className="panel image-build-panel compose-import" aria-label={t("파일에서 빌드")} aria-busy={compose.busy}>
    <header className="section-heading">
      <h2 className="sr-only">{t("파일에서 빌드")}</h2>
      <div className="toolbar">
        {compose.supportsDockerfile && <button className="button" disabled={disabled} onClick={() => void compose.choose('dockerfile')}><Icon name="file" size={16} />{t("Dockerfile 선택")}</button>}
        <button className="button primary" disabled={disabled} onClick={() => void compose.choose('compose')}><Icon name="file" size={16} />{t("Compose 파일 선택")}</button>
      </div>
    </header>
    {!connected && <p className="usage-note">{t("Settings에서 전용 엔진을 시작하면 파일을 가져올 수 있습니다.")}</p>}
    <div className="compose-flow">
      {compose.selection && <>
        {!compose.preview && <p className="mono">{compose.selection.path}</p>}
        {!!compose.selection.profiles?.length && <div className="toolbar compose-environment" role="group" aria-label={t("Compose 프로필")}>
          <strong>{t("Compose 프로필")}</strong>
          {compose.selection.profiles.map(name => <label className="check-label" key={name}>
            <input type="checkbox" disabled={disabled} checked={compose.profiles.includes(name)} onChange={() => compose.toggleProfile(name)} />
            {name}
          </label>)}
        </div>}
        {(compose.preview || !compose.requiredVariables.length) && environmentFile}
        {!compose.preview && <form className="compose-check" key={compose.environmentPath} onSubmit={event => {
          event.preventDefault();
          if (disabled || !compose.trusted) return;
          const data = new FormData(event.currentTarget);
          void compose.load(Object.fromEntries(compose.requiredVariables.map(name => [name, String(data.get(name) ?? '')])));
        }}>
          <label className="acknowledgement check-label">
            <input type="checkbox" checked={compose.trusted} disabled={disabled} onChange={event => compose.setTrusted(event.target.checked)} />
            <span>{t("이 프로젝트를 신뢰하며, Compose가 참조하는 설정·환경 파일 읽기를 허용합니다.")}</span>
          </label>
          {compose.requiredVariables.length > 0 && <div className="compose-variables">
            <strong>{t("필수 환경 변수")}</strong>
            <p className="usage-note">{t(compose.environmentPath
              ? "선택한 환경 파일에서 빠진 값만 입력하세요."
              : "값을 직접 입력하거나 이 프로젝트에서 쓰는 .env 파일을 선택하세요.")}</p>
            {environmentFile}
            <div className="compose-variable-fields">
              {compose.requiredVariables.map((name, index) => <label className="field compose-variable" key={name}>
                <span className="mono">{name}</span>
                <input className="text-input" type="password" name={name} required autoComplete="off" maxLength={16384} disabled={disabled || !compose.trusted} autoFocus={index === compose.requiredVariables.length - 1} />
              </label>)}
            </div>
          </div>}
          <button className="button primary" disabled={disabled || !compose.trusted}>{t("구성 확인")}</button>
        </form>}
        {compose.preview && <ComposeSummary preview={compose.preview} />}
      </>}
      {compose.error && <p className="dialog-error" role="alert">{compose.error}</p>}
      {needsImages && compose.job?.state !== 'running' && <div className="notice info">
        <div><strong>{t("실행에 필요한 이미지")}</strong><p className="mono">{compose.missingImages.join(' · ')}</p></div>
        <button className="button primary" disabled={disabled} onClick={() => void compose.pull()}>{t("필요한 이미지 받기")}</button>
      </div>}
      {compose.job ? <div className="build-result" data-compose-state={compose.job.state}>
        <div className="section-heading">
          <strong className={compose.job.state === 'failed' ? 'danger' : compose.job.state === 'completed' ? 'success' : 'accent'} role="status">
            Compose {compose.job.operation === 'build' ? t("빌드") : compose.job.operation === 'pull' ? t("이미지 다운로드") : t("실행")} · {compose.job.state === 'running' ? t("진행 중") : compose.job.state === 'completed' ? t("완료") : t("실패")}
          </strong>
          <div className="toolbar">
            {buildActions}
            {reviewRun}
          </div>
        </div>
        {compose.job.logs && <p className="usage-note">{t(compose.job.logs)}</p>}
        {compose.job.error && <p className="dialog-error" role="alert">{compose.job.error}</p>}
        {compose.job.state === 'running' && <p className="usage-note">{t("메뉴를 이동해도 작업은 계속됩니다. 완료 또는 제한 시간 종료까지 엔진 중지와 앱 종료가 차단됩니다.")}</p>}
        {compose.job.services?.map(service => <div className="compose-result-service" key={service.id}>
          <div className="toolbar">
            <strong>{service.name}</strong>
            <span>{service.state === 'running' ? t('실행 중') : t(service.state)}</span>
            <span className={service.imageMatches ? 'accent' : 'danger'}>{service.imageMatches ? t('승인한 이미지 적용됨') : t('승인한 이미지와 다름')}</span>
          </div>
          {service.state === 'running' && <ProgramVersion id={service.id} disabled={disabled} />}
        </div>)}
      </div> : compose.preview?.hasBuild
        ? <div className="compose-actions">{buildActions}</div>
        : reviewRun && <div className="compose-actions">{reviewRun}</div>}
      {compose.pollError && <div className="notice error" role="alert"><p>{t("작업 상태 확인 실패:") + " "}{compose.pollError}</p><button className="button small" onClick={() => void compose.poll()}>{t("다시 확인")}</button></div>}
      {(compose.selection || compose.job) && <footer className="build-panel-footer"><button className="button" disabled={compose.busy} onClick={() => void compose.discard()}>{t("파일 선택 닫기")}</button></footer>}
    </div>
    {compose.approval && <ConfirmDialog title={t("Compose 서비스 실행")} label={compose.approval.updatesExistingServices ? "서비스 업데이트 및 시작" : "서비스 생성 및 시작"} busy={compose.working} error={null} acknowledged={compose.acknowledged} onAcknowledge={compose.setAcknowledged} onCancel={compose.cancelApproval} onConfirm={() => void compose.run()}><p>{t(compose.approval.impact)}</p><ComposeSummary preview={compose.approval} /><p className="usage-note">{t("승인은") + " "}{compose.approval.expiresInSeconds}{t("초 동안 유효합니다. 소스·이미지·실행 대상이 변경되면 승인을 다시 받아야 합니다.")}</p></ConfirmDialog>}
    {children}
  </section>;
}
