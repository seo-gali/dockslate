import { Tabs } from '../ui/Tabs';
import { useEffect, useState } from 'react';
import type { EngineProps } from '../App';
import { PageHeader } from '../components';
import Networks from '../Networks';
import Volumes from './Volumes';
import { t } from "../i18n";


export default function Resources(props: EngineProps & { onBusy?: (busy: boolean) => void }) {
  const [tab, setTab] = useState<'volumes' | 'networks'>('volumes');
  const [visited, setVisited] = useState(1);
  const [volumeBusy, setVolumeBusy] = useState(false);
  const [networkBusy, setNetworkBusy] = useState(false);
  useEffect(() => { props.onBusy?.(volumeBusy || networkBusy); }, [volumeBusy, networkBusy, props.onBusy]);
  return <>
    <PageHeader title={t("리소스")}></PageHeader>
    <Tabs label={t('리소스 관리')} value={tab} onChange={value => { if (value === 'networks') setVisited(previous => previous | 2); setTab(value); }} items={[['volumes', t('볼륨')], ['networks', t('네트워크')]]} />
    <div className="list-pane" hidden={tab !== 'volumes'}><Volumes {...props} noPageHeader onBusy={setVolumeBusy} /></div>
    <div className="list-pane" hidden={tab !== 'networks'}>{(visited & 2) !== 0 && <Networks {...props} noPageHeader onBusy={setNetworkBusy} />}</div>
  </>;
}
