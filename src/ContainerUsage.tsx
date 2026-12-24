
import { type Container, type ContainerMetric, type useContainerMetrics } from './api';
import { formatBytes } from './components';
import { t } from "./i18n";


export function metricText(sample: ContainerMetric | undefined, running: boolean) {
  return {
    cpu: !running ? t("중지됨") : sample?.cpuPercent == null ? t("미확인") : `${sample.cpuPercent.toFixed(2)}%`,
    memory: !running ? t("중지됨") : sample?.memoryUsageBytes == null ? t("미확인") : formatBytes(sample.memoryUsageBytes),
    memoryPercent: !running || sample?.memoryPercent == null ? '' : `${sample.memoryPercent.toFixed(1)}%`,
  };
}
export function ContainerUsage({ containers, metrics }: { containers: Container[]; metrics: ReturnType<typeof useContainerMetrics> }) {
  const running = containers.filter(container => ['running', 'paused', 'restarting'].includes(container.state));
  const byId = new Map(metrics.data?.samples.map(sample => [sample.id, sample]) ?? []);
  const samples = running.map(container => byId.get(container.id));
  const cpu = samples.every(sample => sample?.cpuPercent != null) ? samples.reduce((sum, sample) => sum + sample!.cpuPercent!, 0) : null;
  const memory = samples.every(sample => sample?.memoryUsageBytes != null) ? samples.reduce((sum, sample) => sum + sample!.memoryUsageBytes!, 0) : null;
  return <div className="container-usage" aria-label={t("컨테이너 사용량")}><div data-tooltip={metrics.data?.engineCpuCount != null ? t('CPU 1개 = 100% · {count}개 합산 최대 {max}%', { count: metrics.data.engineCpuCount, max: metrics.data.engineCpuCount * 100 }) : t('엔진 CPU 수 확인 중')}><span className="muted">{t("컨테이너 CPU")}</span><strong>{cpu === null ? t("미확인") : `${cpu.toFixed(2)}%`}{metrics.data?.engineCpuCount != null && <small> / {metrics.data.engineCpuCount * 100}%</small>}</strong></div><div data-tooltip={metrics.loading ? t('백그라운드에서 사용량 측정 중…') : t('목록 갱신 시 측정 · Linux 파일 캐시 제외')}><span className="muted">{t("컨테이너 메모리")}</span><strong>{memory === null ? t("미확인") : formatBytes(memory)}{metrics.data?.memoryTotalBytes != null && <small> / {formatBytes(metrics.data.memoryTotalBytes)}</small>}</strong>{metrics.error && <p className="danger">{metrics.error}</p>}</div></div>;
}
