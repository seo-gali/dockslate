$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '..\src-tauri\installer\user-path.ps1')
. (Join-Path $PSScriptRoot '..\src-tauri\scripts\cli-registration.ps1')
$options = [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames
$scratch = 'Software\DockSlate\InstallerPathVerification\' + [guid]::NewGuid().ToString('N')
$fixture = $null
$checks = [Collections.Generic.List[string]]::new()
$bin = 'C:\Program Files\DockSlate 한글\bin'
$commandFixture = Join-Path ([IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\.analysis'))) ('cli-path-' + [guid]::NewGuid().ToString('N'))

function Assert-Path([bool]$condition, [string]$message) {
    if (!$condition) { throw $message }
}

$userKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
$machineKey = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey('SYSTEM\CurrentControlSet\Control\Session Manager\Environment')
$beforeUser = if ($userKey) { $userKey.GetValue('Path', $null, $options) } else { $null }
$beforeMachine = $machineKey.GetValue('Path', $null, $options)
$beforeUserKind = if ($userKey -and $userKey.GetValueNames() -contains 'Path') { $userKey.GetValueKind('Path') } else { $null }
try {
    $savedPath = $env:Path
    try {
        $owned = Join-Path $commandFixture 'DockSlate 한글\bin'
        $foreign = Join-Path $commandFixture 'Docker\resources\bin'
        $null = [IO.Directory]::CreateDirectory($owned)
        $null = [IO.Directory]::CreateDirectory($foreign)
        $expectedCli = Join-Path $owned 'docker.exe'
        [IO.File]::WriteAllBytes($expectedCli, [byte[]]@())
        [IO.File]::WriteAllBytes((Join-Path $foreign 'docker.exe'), [byte[]]@())
        foreach ($path in @(($owned + ';' + $foreign), ($foreign + ';' + $owned))) {
            $env:Path = $path
            Assert-DockSlateCliRegistration $expectedCli
        }
        Assert-Path (@(Get-Command docker -CommandType Application -All)[0].Path -ceq (Join-Path $foreign 'docker.exe')) 'A conflicting Docker command was reordered.'
        $checks.Add('CLI registration: both command orders accepted; existing Docker priority preserved')
        foreach ($path in @($foreign, '')) {
            $env:Path = $path
            $rejected = $false
            try { Assert-DockSlateCliRegistration $expectedCli } catch { $rejected = $true }
            Assert-Path $rejected 'An unregistered DockSlate CLI was accepted.'
        }
        $checks.Add('CLI registration: foreign-only and missing command rejected')
    } finally { $env:Path = $savedPath }
    $fixture = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($scratch)
    $maxOriginalLength = 32766 - 1 - $bin.Length
    $cases = @(@{name='absent PATH'; length=-1; kind='ExpandString'})
    foreach ($kind in @('String', 'ExpandString')) {
        foreach ($length in @(0, 64, 1023, 1024, 1199, 2047, 2048, 10000, $maxOriginalLength)) {
            $cases += @{name="$length-character $kind PATH"; length=$length; kind=$kind}
        }
    }
    foreach ($case in $cases) {
        $environmentKey = $fixture.CreateSubKey($case.name + '\Environment')
        $installerKey = $fixture.CreateSubKey($case.name + '\Installer')
        try {
            $original = ''
            if ($case.length -gt 0) {
                $prefix = ';%USERPROFILE%\工具;;C:\Other App;'
                $original = $prefix + ('x' * ($case.length - $prefix.Length - 1)) + ';'
            }
            $kind = [Microsoft.Win32.RegistryValueKind]::$($case.kind)
            if ($case.length -ge 0) { $environmentKey.SetValue('Path', $original, $kind) }
            Update-DockSlateUserPath $environmentKey $installerKey check $bin
            Assert-Path ($environmentKey.GetValue('Path', $null, $options) -ceq $(if ($case.length -lt 0) { $null } else { $original })) 'Check modified PATH.'
            Update-DockSlateUserPath $environmentKey $installerKey install $bin
            $installed = $environmentKey.GetValue('Path', $null, $options)
            $expected = if ($original.Length -gt 0) { $original + ';' + $bin } else { $bin }
            Assert-Path ($installed -ceq $expected) 'Installation truncated or expanded PATH.'
            Assert-Path ($environmentKey.GetValueKind('Path') -eq $kind) 'Installation changed the registry type.'
            Update-DockSlateUserPath $environmentKey $installerKey install $bin
            Assert-Path ($environmentKey.GetValue('Path', $null, $options) -ceq $installed) 'Reinstallation duplicated PATH.'
            $environmentKey.SetValue('Path', $installed + ';C:\Added Later', $kind)
            Update-DockSlateUserPath $environmentKey $installerKey uninstall $bin
            $expected = if ($original.Length -gt 0) { $original + ';C:\Added Later' } else { 'C:\Added Later' }
            Assert-Path ($environmentKey.GetValue('Path', $null, $options) -ceq $expected) 'Removal lost unrelated PATH entries.'
            Assert-Path ($environmentKey.GetValueKind('Path') -eq $kind) 'Removal changed the registry type.'
            Assert-Path ($installerKey.ValueCount -eq 0) 'Removal left ownership values.'
            $environmentKey.DeleteValue('Path', $false)
            if ($case.length -ge 0) { $environmentKey.SetValue('Path', $original, $kind) }
            Update-DockSlateUserPath $environmentKey $installerKey install $bin
            Update-DockSlateUserPath $environmentKey $installerKey uninstall $bin
            Assert-Path ($environmentKey.GetValue('Path', $null, $options) -ceq $(if ($case.length -lt 0) { $null } else { $original })) 'Removal failed to restore the original absent/empty value.'
            $checks.Add($case.name + ': check, install, reinstall, remove, preserve subsequent edits')
        } finally { $installerKey.Dispose(); $environmentKey.Dispose() }
    }
    $environmentKey = $fixture.CreateSubKey('guards\Environment')
    $installerKey = $fixture.CreateSubKey('guards\Installer')
    try {
        $original = 'C:\Other;' + $bin.ToUpperInvariant() + ';'
        $environmentKey.SetValue('Path', $original, [Microsoft.Win32.RegistryValueKind]::String)
        Update-DockSlateUserPath $environmentKey $installerKey install $bin
        Update-DockSlateUserPath $environmentKey $installerKey uninstall $bin
        Assert-Path ($environmentKey.GetValue('Path') -ceq $original -and $installerKey.ValueCount -eq 0) 'An existing user-owned entry was changed.'
        $checks.Add('preexisting entry: case-insensitive duplicate check and ownership preservation')
        $environmentKey.SetValue('Path', 42, [Microsoft.Win32.RegistryValueKind]::DWord)
        $rejected = $false
        try { Update-DockSlateUserPath $environmentKey $installerKey install $bin } catch { $rejected = $true }
        Assert-Path ($rejected -and $environmentKey.GetValue('Path') -eq 42 -and $installerKey.ValueCount -eq 0) 'An unsupported registry value was changed.'
        $checks.Add('unsupported registry type: rejected without changes')
        foreach ($kind in @([Microsoft.Win32.RegistryValueKind]::String, [Microsoft.Win32.RegistryValueKind]::ExpandString)) {
            foreach ($length in @(($maxOriginalLength + 1), ($maxOriginalLength + 2), 32760)) {
                $original = 'x' * $length
                $environmentKey.SetValue('Path', $original, $kind)
                $rejected = $false
                try { Update-DockSlateUserPath $environmentKey $installerKey install $bin } catch { $rejected = $true }
                Assert-Path ($rejected -and $environmentKey.GetValue('Path', $null, $options) -ceq $original -and $installerKey.ValueCount -eq 0) 'The Windows PATH limit was not enforced before changes.'
                Assert-Path ($environmentKey.GetValueKind('Path') -eq $kind) 'Length rejection changed the registry type.'
            }
        }
        $checks.Add('Windows length limit: rejected without changes')
    } finally { $installerKey.Dispose(); $environmentKey.Dispose() }

    $runKey = $fixture.CreateSubKey('Startup')
    try {
        $executable = 'C:\Program Files\DockSlate 한글\dockslate.exe'
        $prefix = '"' + $executable + '"'
        foreach ($suffix in @('', ' --startup engine', ' --startup app', ' --startup both')) {
            $runKey.SetValue('DockSlate', $prefix.ToUpperInvariant() + $suffix, [Microsoft.Win32.RegistryValueKind]::String)
            Remove-DockSlateStartupRegistration $runKey $executable
            Assert-Path ($runKey.GetValueNames() -notcontains 'DockSlate') 'Uninstall retained its owned startup command.'
        }
        foreach ($foreign in @('"C:\Other\dockslate.exe" --startup both', ($prefix + ' --unrecognized'), ('cmd /c ' + $prefix))) {
            $runKey.SetValue('DockSlate', $foreign, [Microsoft.Win32.RegistryValueKind]::String)
            Remove-DockSlateStartupRegistration $runKey $executable
            Assert-Path ($runKey.GetValue('DockSlate') -ceq $foreign) 'Uninstall changed a foreign startup command.'
        }
        $runKey.SetValue('DockSlate', $prefix + ' --startup both', [Microsoft.Win32.RegistryValueKind]::ExpandString)
        Remove-DockSlateStartupRegistration $runKey $executable
        Assert-Path ($runKey.GetValueNames() -contains 'DockSlate') 'Uninstall removed an unsupported registry value.'
        $checks.Add('startup uninstall: four owned modes removed; foreign path, flags, command and value type preserved')
    } finally { $runKey.Dispose() }

    $saved = @{}
    foreach ($name in @('DOCKSLATE_PATH_SCRIPT','DOCKSLATE_PATH_MODE','DOCKSLATE_PATH_BIN')) { $saved[$name] = [Environment]::GetEnvironmentVariable($name) }
    try {
        $env:DOCKSLATE_PATH_SCRIPT = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\src-tauri\installer\user-path.ps1'))
        $env:DOCKSLATE_PATH_MODE = 'check'
        $env:DOCKSLATE_PATH_BIN = $bin
        & (Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe') -NoLogo -NoProfile -NonInteractive -Command '& ([scriptblock]::Create([IO.File]::ReadAllText($env:DOCKSLATE_PATH_SCRIPT)))'
        Assert-Path ($LASTEXITCODE -eq 0) 'The actual installer PowerShell command failed its read-only check.'
        $checks.Add('installer child process: actual user PATH read-only check')
    } finally {
        foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name,$saved[$name],'Process') }
    }
    $afterUser = if ($userKey) { $userKey.GetValue('Path', $null, $options) } else { $null }
    $afterUserKind = if ($userKey -and $userKey.GetValueNames() -contains 'Path') { $userKey.GetValueKind('Path') } else { $null }
    Assert-Path ($afterUser -ceq $beforeUser -and $afterUserKind -eq $beforeUserKind) 'The real user PATH changed.'
    Assert-Path ($machineKey.GetValue('Path', $null, $options) -ceq $beforeMachine) 'The real machine PATH changed.'
    [ordered]@{ passed=$true; checks=$checks.ToArray(); realUserPathUnchanged=$true; realMachinePathUnchanged=$true; engineChanged=$false } | ConvertTo-Json -Depth 4
} finally {
    if (Test-Path -LiteralPath $commandFixture) {
        $target = [IO.Path]::GetFullPath($commandFixture)
        if ([IO.Path]::GetDirectoryName($target) -cne [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\.analysis'))) { throw 'Invalid command fixture cleanup target.' }
        if (@(Get-ChildItem -LiteralPath $target -Recurse -Force | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint }).Count) { throw 'The command fixture contains a reparse point.' }
        Remove-Item -LiteralPath $target -Recurse -Force
    }
    if ($fixture) { $fixture.Dispose(); [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($scratch, $false) }
    if ($userKey) { $userKey.Dispose() }
    $machineKey.Dispose()
}
