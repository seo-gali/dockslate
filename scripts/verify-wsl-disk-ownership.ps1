$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$projectRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$analysisRoot = Join-Path $projectRoot '.analysis'
$source = Join-Path $projectRoot 'src-tauri/scripts/wsl-disks.ps1'
$tokens = $null
$parseErrors = $null
$ast = [Management.Automation.Language.Parser]::ParseInput([IO.File]::ReadAllText($source, [Text.Encoding]::UTF8), [ref]$tokens, [ref]$parseErrors)
if ($parseErrors.Count) { throw 'The WSL disk source could not be parsed.' }
$functions = @('Get-LocalPath', 'Assert-PlainPath', 'Read-OwnershipJson', 'Close-OwnedRuntime', 'Get-OwnedRuntimePaths', 'Get-OwnedRuntime', 'Initialize-FileIdentity', 'Get-StreamHash')
foreach ($name in $functions) {
    $definition = @($ast.FindAll({param($node) $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -ceq $name}, $false))
    if ($definition.Count -ne 1) { throw ('Expected one production function: ' + $name) }
    . ([scriptblock]::Create($definition[0].Extent.Text))
}
$runtimeSource = [IO.File]::ReadAllText((Join-Path $projectRoot 'src-tauri/scripts/runtime-control.ps1'))
$rootfsMatch = [regex]::Match($runtimeSource, '(?m)^\$rootfsHash = ''([^'']+)''')
$engineMatch = [regex]::Match($runtimeSource, '(?m)^\$engineVersion = ''([^'']+)''')
if (!$rootfsMatch.Success -or !$engineMatch.Success) { throw 'The runtime image contract is unavailable.' }
$fixtureRoot = Join-Path $analysisRoot ('wsl-disk-owner-' + [guid]::NewGuid().ToString('N'))
$registryPrefix = 'Software\DockSlateTests\WslDiskOwnershipVerification\'
$registryPath = $registryPrefix + [guid]::NewGuid().ToString('D')
$registry = $null
$junction = $null
$checks = [Collections.Generic.List[string]]::new()
$fixtureUsers = @('Alice', ('Bob ' + [char]0xD55C + [char]0xAE00))

function Assert-Result([bool]$condition, [string]$message) {
    if (!$condition) { throw $message }
}
function Assert-Rejected([scriptblock]$command, [string]$message) {
    $rejected = $false
    try { $null = & $command } catch { $rejected = $true }
    Assert-Result $rejected $message
}
function Get-PathVariants([string]$path) {
    foreach ($spelling in @($path, $path.ToUpperInvariant())) {
        foreach ($prefix in @('', '\\?\')) {
            foreach ($suffix in @('', '\')) { $prefix + $spelling + $suffix }
        }
    }
}
function Write-FixtureJson([string]$file, $value) {
    $resolved = [IO.Path]::GetFullPath($file)
    Assert-Result ($resolved.StartsWith($fixtureRoot + '\', [StringComparison]::OrdinalIgnoreCase)) 'Fixture writes must remain in the verification directory.'
    [IO.File]::WriteAllText($resolved, ($value | ConvertTo-Json -Depth 5), [Text.UTF8Encoding]::new($false))
}
function New-OwnedFixture([string]$user) {
    $runtime = Join-Path $fixtureRoot ('Users\' + $user + '\AppData\Local\DockSlateData\runtime')
    $install = Join-Path $runtime 'wsl'
    $null = [IO.Directory]::CreateDirectory($install)
    [IO.File]::WriteAllBytes((Join-Path $install 'ext4.vhdx'), [byte[]]@(0,1,2,3))
    [IO.File]::WriteAllBytes((Join-Path $runtime 'mutation.lock'), [byte[]]@())
    $id = [guid]::NewGuid().ToString('B')
    $marker = [ordered]@{schema=1; owner='DockSlate'; distribution='DockSlate'; state='installed'; installId=[guid]::NewGuid().ToString('D'); registrationId=$id; installPath=$install; rootfsSha256=$rootfsMatch.Groups[1].Value; engineVersion=$engineMatch.Groups[1].Value}
    Write-FixtureJson (Join-Path $runtime 'ownership.json') $marker
    Write-FixtureJson (Join-Path $runtime 'operation.json') @{state='completed'}
    $key = $registry.CreateSubKey($id)
    try { $key.SetValue('DistributionName', 'DockSlate'); $key.SetValue('BasePath', $install) } finally { $key.Dispose() }
    return [pscustomobject]@{runtime=$runtime; install=$install; marker=$marker; entry=[pscustomobject]@{id=$id; distribution='DockSlate'; version=2; vhdFileName='ext4.vhdx'; basePath=$install; path=(Join-Path $install 'ext4.vhdx')}}
}

try {
    $null = [IO.Directory]::CreateDirectory($fixtureRoot)
    $registry = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($registryPath)
    $drives = @([IO.DriveInfo]::GetDrives() | Where-Object { $_.DriveType -eq [IO.DriveType]::Fixed -or $_.DriveType -eq [IO.DriveType]::Removable })
    Assert-Result ($drives.Count -gt 0) 'No local drive was available for path verification.'
    foreach ($drive in $drives) {
        foreach ($user in $fixtureUsers) {
            $normal = $drive.Name + 'Users\' + $user + '\AppData\Local\DockSlateData\runtime\wsl'
            foreach ($variant in (Get-PathVariants $normal)) {
                $paths = Get-OwnedRuntimePaths $variant
                Assert-Result ($paths.installPath.Equals($normal, [StringComparison]::OrdinalIgnoreCase)) 'The registered install directory changed during path resolution.'
                Assert-Result ($paths.runtimeRoot.Equals([IO.Path]::GetDirectoryName($normal), [StringComparison]::OrdinalIgnoreCase)) 'The registered runtime parent was not resolved.'
            }
        }
        $legacy = $drive.Name + 'Program Files\DockSlate\runtime\wsl'
        Assert-Result ((Get-OwnedRuntimePaths ('\\?\' + $legacy)).installPath.Equals($legacy, [StringComparison]::OrdinalIgnoreCase)) 'The existing installation-relative layout was rejected.'
    }
    foreach ($invalid in @('relative\wsl', '\\server\share\wsl', '\\.\C:\wsl', 'C:\runtime\other', 'C:\runtime\wsl:stream')) {
        Assert-Rejected { Get-OwnedRuntimePaths $invalid } 'An unsupported runtime layout was accepted.'
    }
    $checks.Add('registered path: local drives, users, extended prefix, case and trailing separators; unsupported layouts rejected')
    foreach ($user in $fixtureUsers) {
        $fixture = New-OwnedFixture $user
        try {
            foreach ($variant in (Get-PathVariants $fixture.install)) {
                $fixture.entry.basePath = $variant
                $owner = Get-OwnedRuntime $fixture.entry
                Assert-Result ($owner.owner -ceq 'DockSlate' -and $owner.path.Equals($fixture.install, [StringComparison]::OrdinalIgnoreCase)) 'The current verified registration was rejected.'
            }
            $fixture.entry.basePath = $fixture.install
            $held = Get-OwnedRuntime $fixture.entry $true
            try {
                $null = Get-OwnedRuntime $fixture.entry $false $held
                Assert-Result $held.mutationStream.CanRead 'Revalidation closed the held mutation lock.'
            } finally { Close-OwnedRuntime $held }
            $checks.Add('owned metadata and held-lock revalidation: ' + $user)
            $fixture.marker.owner = 'DifferentOwner'
            Write-FixtureJson (Join-Path $fixture.runtime 'ownership.json') $fixture.marker
            Assert-Rejected { Get-OwnedRuntime $fixture.entry } 'A different metadata owner was accepted.'
            $fixture.marker.owner = 'DockSlate'
            $fixture.marker.registrationId = [guid]::NewGuid().ToString('D')
            Write-FixtureJson (Join-Path $fixture.runtime 'ownership.json') $fixture.marker
            Assert-Rejected { Get-OwnedRuntime $fixture.entry } 'An unrelated registration ID was accepted.'
            $fixture.marker.registrationId = $fixture.entry.id
            $fixture.marker.installPath = Join-Path $fixtureRoot 'Other\runtime\wsl'
            Write-FixtureJson (Join-Path $fixture.runtime 'ownership.json') $fixture.marker
            Assert-Rejected { Get-OwnedRuntime $fixture.entry } 'A different marker installation path was accepted.'
            $fixture.marker.installPath = $fixture.install
            Write-FixtureJson (Join-Path $fixture.runtime 'ownership.json') $fixture.marker
            $fixture.entry.path = Join-Path $fixtureRoot 'other.vhdx'
            Assert-Rejected { Get-OwnedRuntime $fixture.entry } 'A disk outside the registration directory was accepted.'
            $fixture.entry.path = Join-Path $fixture.install 'ext4.vhdx'
            Write-FixtureJson (Join-Path $fixture.runtime 'operation.json') @{state='failed'}
            Assert-Result ((Get-OwnedRuntime $fixture.entry).owner -ceq 'DockSlate') 'A previous failed operation erased verified inventory ownership.'
            Assert-Rejected { Get-OwnedRuntime $fixture.entry $true } 'Compaction accepted a failed operation.'
            Write-FixtureJson (Join-Path $fixture.runtime 'operation.json') @{state='running'}
            Assert-Rejected { Get-OwnedRuntime $fixture.entry $true } 'Compaction accepted an active operation.'
            Write-FixtureJson (Join-Path $fixture.runtime 'operation.json') @{state='completed'}
            $checks.Add('wrong owner, registration, installation and disk rejected; failed operation retained in inventory and blocked for compaction: ' + $user)
            $duplicate = [guid]::NewGuid().ToString('B')
            $key = $registry.CreateSubKey($duplicate)
            try { $key.SetValue('DistributionName', 'OtherDistribution'); $key.SetValue('BasePath', $fixture.install) } finally { $key.Dispose() }
            try { Assert-Rejected { Get-OwnedRuntime $fixture.entry } 'A shared disk registration was accepted.' } finally { $registry.DeleteSubKeyTree($duplicate, $false) }
            $junction = Join-Path $fixtureRoot 'runtime-junction'
            $null = New-Item -ItemType Junction -Path $junction -Target $fixture.runtime
            $fixture.entry.basePath = Join-Path $junction 'wsl'
            $fixture.entry.path = Join-Path $fixture.entry.basePath 'ext4.vhdx'
            try { Assert-Rejected { Get-OwnedRuntime $fixture.entry } 'A redirected runtime ancestor was accepted.' }
            finally { [IO.Directory]::Delete($junction); $junction = $null }
            Assert-Result ([IO.File]::Exists((Join-Path $fixture.install 'ext4.vhdx'))) 'Removing the fixture junction changed its target.'
            $checks.Add('duplicate registration and reparse ancestor rejected: ' + $user)
        } finally { $registry.DeleteSubKeyTree($fixture.entry.id, $false) }
    }
    $sourceStream = [IO.File]::OpenRead($source)
    try { $sourceHash = (Get-StreamHash $sourceStream).ToUpperInvariant() } finally { $sourceStream.Dispose() }
    $result = [ordered]@{passed=$true; productionSourceSha256=$sourceHash; functionsExtracted=$functions; checks=$checks.ToArray(); localDrives=$drives.Name; testRegistryPrefix=$registryPrefix; realLxssRegistryRead=$false; realWslCommandsRun=$false; realVhdxChanged=$false; engineChanged=$false}
    $json = $result | ConvertTo-Json -Depth 5
    [IO.File]::WriteAllText((Join-Path $analysisRoot 'wsl-disk-ownership-result.json'), $json, [Text.UTF8Encoding]::new($false))
    $json
} catch {
    $failure = [ordered]@{passed=$false; message=$_.Exception.Message; line=$_.InvocationInfo.ScriptLineNumber; source=$_.InvocationInfo.ScriptName; realLxssRegistryRead=$false; realWslCommandsRun=$false; realVhdxChanged=$false}
    [IO.File]::WriteAllText((Join-Path $analysisRoot 'wsl-disk-ownership-result.json'), ($failure | ConvertTo-Json -Depth 4), [Text.UTF8Encoding]::new($false))
    throw
} finally {
    if ($registry) { $registry.Dispose() }
    if ($registryPath.StartsWith($registryPrefix, [StringComparison]::Ordinal) -and [guid]::Parse($registryPath.Substring($registryPrefix.Length)) -ne [guid]::Empty) { [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($registryPath, $false) }
    if ($junction -and (Test-Path -LiteralPath $junction)) { [IO.Directory]::Delete($junction) }
    if (Test-Path -LiteralPath $fixtureRoot) {
        $resolved = [IO.Path]::GetFullPath($fixtureRoot)
        Assert-Result ([IO.Path]::GetDirectoryName($resolved) -ceq $analysisRoot) 'Invalid verification cleanup boundary.'
        Assert-Result (((Get-Item -LiteralPath $resolved).Attributes -band [IO.FileAttributes]::ReparsePoint) -eq 0) 'The fixture root is redirected.'
        Assert-Result (@(Get-ChildItem -LiteralPath $resolved -Recurse -Force | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint }).Count -eq 0) 'The fixture contains a reparse point.'
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
