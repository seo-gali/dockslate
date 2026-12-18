import { useState } from 'react';
import { backend } from './api';
import { errorMessage } from './components';
import { t } from './i18n';

const programs = [
  ['node', 'Node.js'], ['npm', 'npm'], ['deno', 'Deno'], ['bun', 'Bun'],
  ['python3', 'Python 3'], ['python', 'Python'], ['java', 'Java'], ['dotnet', '.NET'],
  ['go', 'Go'], ['php', 'PHP'], ['ruby', 'Ruby'], ['rustc', 'Rust'],
  ['postgres', 'PostgreSQL'], ['psql', 'psql'], ['mysqld', 'MySQL Server'],
  ['mysql', 'MySQL Client'], ['mariadbd', 'MariaDB'], ['redis-server', 'Redis'],
  ['mongod', 'MongoDB'], ['nginx', 'NGINX'],
];

export function ProgramVersion({ id, disabled }: { id: string; disabled?: boolean }) {
  const [program, setProgram] = useState('');
  const [checking, setChecking] = useState(false);
  const [version, setVersion] = useState('');
  const [error, setError] = useState('');
  const check = async () => {
    if (!program || checking || disabled) return;
    setChecking(true); setVersion(''); setError('');
    try { setVersion(await backend('container_program_version', { id, program })); }
    catch (failure) { setError(errorMessage(failure)); }
    finally { setChecking(false); }
  };
  return <div className="toolbar program-version">
    <select aria-label={t('프로그램 선택')} value={program} disabled={disabled || checking}
      onChange={event => { setProgram(event.target.value); setVersion(''); setError(''); }}>
      <option value="">{t('프로그램 선택')}</option>
      {programs.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
    </select>
    <button type="button" className="button" disabled={!program || disabled || checking} onClick={() => void check()}>
      {checking ? t('확인 중…') : t('버전 확인')}
    </button>
    {version && <output className="mono">{version}</output>}
    {error && <span className="dialog-error" role="alert">{error}</span>}
  </div>;
}
