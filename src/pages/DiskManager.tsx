import { Tabs } from '../ui/Tabs';
import { useCallback, useEffect, useState } from 'react';
import { type EngineProps } from '../App';
import { Icon, PageHeader } from '../components';
import DockerUsage from './DockerUsage';
import WslDisks from './WslDisks';
import type { useDockSlateRuntime } from '../runtime';
import { t } from "../i18n";


export default function DiskManager(props: EngineProps & { onDiskBusy: (busy: boolean) => void; runtime: ReturnType<typeof useDockSlateRuntime>; dockerTabRequest: number; openWsl?: boolean }) {
  const [tab, setTab] = useState<'docker' | 'wsl'>(props.openWsl ? 'wsl' : 'docker');
  const [wslVisited, setWslVisited] = useState(!!props.openWsl);
  const [compacting, setCompacting] = useState(false);
  const updateCompacting = useCallback((busy: boolean) => { setCompacting(busy); props.onDiskBusy(busy); }, [props.onDiskBusy]);
  const onWslLoading = useCallback((_loading: boolean) => {}, []);
  useEffect(() => { if (props.dockerTabRequest > 0) setTab('docker'); }, [props.dockerTabRequest]);
  return <><PageHeader title={t("Disk Manager")}></PageHeader><Tabs label={t('디스크 관리 종류')} value={tab} onChange={value => { if (value === 'wsl') setWslVisited(true); setTab(value); }} items={[['docker', <><Icon name="images" size={16} />{t('Docker Usage')}</>, { disabled: compacting }], ['wsl', <><Icon name="disk" size={16} />{t('WSL Disks')}</>, { disabled: compacting }]]} /><div data-tab="docker" className="list-pane" hidden={tab !== 'docker'}><DockerUsage {...props} /></div><div data-tab="wsl" className="list-pane" hidden={tab !== 'wsl'}>{wslVisited && <WslDisks revision={0} onLoading={onWslLoading} onCompacting={updateCompacting} runtime={props.runtime} openRuntimeSettings={props.openRuntimeSettings} />}</div></>;
}
