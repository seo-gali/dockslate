[CmdletBinding()]
param(
    [string]$OutputDirectory,
    [switch]$AllowDownload,
    [switch]$VerifyOnly,
    [switch]$UseSystemRust,
    [ValidatePattern('^[0-9a-fA-F]{64}$')][string]$ExpectedChecksumSha256
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).ProviderPath
$version = (Get-Content -LiteralPath (Join-Path $root 'package.json') -Raw -Encoding UTF8 | ConvertFrom-Json).version
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Invalid Windows release version.' }
if (!$OutputDirectory) {
    if ($VerifyOnly) { throw 'Specify -OutputDirectory for -VerifyOnly.' }
    $OutputDirectory = '.analysis/pkg-' + $version + '-' + [guid]::NewGuid().ToString('N').Substring(0, 8)
}
$output = [IO.Path]::GetFullPath([IO.Path]::Combine($root, $OutputDirectory))
$rootPrefix = $root + [IO.Path]::DirectorySeparatorChar
if (!$output.StartsWith($rootPrefix, [StringComparison]::OrdinalIgnoreCase)) { throw 'Release output must remain inside the workspace.' }
for ($directory = $output; $directory.StartsWith($rootPrefix, [StringComparison]::OrdinalIgnoreCase); $directory = [IO.Path]::GetDirectoryName($directory)) {
    if ((Test-Path -LiteralPath $directory) -and ((Get-Item -LiteralPath $directory).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Release paths must not contain reparse points.'
    }
}

$installer = "DockSlate_${version}_x64-setup.exe"
$legal = "DockSlate-$version-third-party-licenses.zip"
$files = @($installer, "DockSlate-$version-windows-x64.zip", $legal)

function Get-VerifiedFiles {
    $checksumPath = Join-Path $output 'SHA256SUMS.txt'
    $checksum = Get-Item -LiteralPath $checksumPath
    if ($checksum.PSIsContainer -or ($checksum.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Expected a regular SHA256SUMS.txt file.' }
    $checksumHash = (Get-FileHash -LiteralPath $checksumPath -Algorithm SHA256).Hash
    if ($ExpectedChecksumSha256 -and $checksumHash -ne $ExpectedChecksumSha256) { throw 'SHA256SUMS.txt differs from the expected SHA-256.' }
    $hashes = @{}
    foreach ($line in Get-Content -LiteralPath $checksumPath -Encoding UTF8) {
        if ($line -cnotmatch '^([0-9a-fA-F]{64})  ([A-Za-z0-9_.-]+)$' -or $Matches[2] -cnotin $files -or $hashes.ContainsKey($Matches[2])) {
            throw 'Unexpected or duplicate entry in SHA256SUMS.txt.'
        }
        $hashes[$Matches[2]] = $Matches[1]
    }
    foreach ($name in $files) {
        $file = Get-Item -LiteralPath (Join-Path $output $name)
        if ($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Expected a regular release file: $name" }
        $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
        if ($hash -ne $hashes[$name]) { throw "Release SHA-256 mismatch: $name" }
        [ordered]@{ file = $name; bytes = $file.Length; sha256 = $hash }
    }
    [ordered]@{ file = 'SHA256SUMS.txt'; bytes = $checksum.Length; sha256 = $checksumHash }
}

if ($VerifyOnly) {
    [ordered]@{ version = $version; directory = $output; files = @(Get-VerifiedFiles) } | ConvertTo-Json -Depth 4
    return
}

$sourceCommit = & git -C $root rev-parse HEAD
if ($LASTEXITCODE -ne 0) { throw 'Cannot read the build source commit.' }
$workingChanges = @(& git -C $root status --porcelain)
if ($LASTEXITCODE -ne 0) { throw 'Cannot read the build working tree status.' }
if (Test-Path -LiteralPath $output) { throw 'Choose a new output directory to preserve the previous build.' }
$newOutput = New-Item -ItemType Directory -Path $output
$target = Join-Path $root 'src-tauri/target'
$toolRoot = Join-Path $target '.tauri/NSIS'
$toolPins = @(
    @{ file = 'nsis-3.11.zip'; url = 'https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.11/nsis-3.11.zip'; sha256 = 'C7D27F780DDB6CFFB4730138CD1591E841F4B7EDB155856901CDF5F214394FA1' },
    @{ file = 'nsis_tauri_utils.dll'; url = 'https://github.com/tauri-apps/nsis-tauri-utils/releases/download/nsis_tauri_utils-v0.5.3/nsis_tauri_utils.dll'; sha256 = '5BA143B5DB4A87D32D6E7802E033330AAE56CBCEABE0D1E3BA41948385AD4709' }
)

function Invoke-Checked([string]$Program, [string[]]$CommandArguments) {
    & $Program @CommandArguments
    if ($LASTEXITCODE -ne 0) { throw "$Program $($CommandArguments -join ' ') exited with code $LASTEXITCODE." }
}

function Initialize-Nsis {
    if (Test-Path -LiteralPath $toolRoot) { return }
    if (!$AllowDownload) { throw 'Verified NSIS cache is missing. Run with -AllowDownload to obtain the pinned tools.' }
    $bootstrap = Join-Path $output 'nsis-tools'
    New-Item -ItemType Directory -Path $bootstrap | Out-Null
    foreach ($asset in $toolPins) {
        $destination = Join-Path $bootstrap $asset.file
        Invoke-WebRequest -UseBasicParsing -Uri $asset.url -OutFile $destination -TimeoutSec 180
        if ((Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash -cne $asset.sha256) { throw "NSIS SHA-256 mismatch: $($asset.file)" }
    }
    $expanded = Join-Path $bootstrap 'expanded'
    [IO.Compression.ZipFile]::ExtractToDirectory((Join-Path $bootstrap $toolPins[0].file), $expanded)
    $source = Join-Path $expanded 'nsis-3.11'
    if (!(Test-Path -LiteralPath (Join-Path $source 'makensis.exe') -PathType Leaf)) { throw 'Unexpected NSIS archive layout.' }
    $plugins = Join-Path $source 'Plugins/x86-unicode/additional'
    New-Item -ItemType Directory -Path $plugins -Force | Out-Null
    $utility = Join-Path $plugins 'nsis_tauri_utils.dll'
    Copy-Item -LiteralPath (Join-Path $bootstrap $toolPins[1].file) -Destination $utility
    New-Item -ItemType Directory -Path ([IO.Path]::GetDirectoryName($toolRoot)) -Force | Out-Null
    Copy-Item -LiteralPath $source -Destination $toolRoot -Recurse
}

$savedVariables = @{}
foreach ($name in @('CARGO_TARGET_DIR', 'LOCALAPPDATA', 'COREPACK_HOME', 'COREPACK_ENABLE_NETWORK')) {
    $savedVariables[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
}
Push-Location -LiteralPath $root
$rustEnvironment = $null
try {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $env:LOCALAPPDATA = Join-Path $newOutput.FullName 'native-profile'
    if (!$env:COREPACK_HOME) { $env:COREPACK_HOME = Join-Path $root '.analysis/corepack' }
    if (!$AllowDownload) { $env:COREPACK_ENABLE_NETWORK = '0' }
    New-Item -ItemType Directory -Path $env:LOCALAPPDATA | Out-Null
    $env:CARGO_TARGET_DIR = $target
    . "$PSScriptRoot/windows-rust-environment.ps1"
    $rustEnvironment = Initialize-DockSlateRustEnvironment -ProjectRoot $root -UseSystemRust:$UseSystemRust
    if ($AllowDownload) {
        Invoke-Checked corepack.cmd @('pnpm', 'install', '--frozen-lockfile', '--ignore-scripts')
        Invoke-Checked cargo.exe @('fetch', '--locked', '--manifest-path', 'src-tauri/Cargo.toml')
    }
    & "$PSScriptRoot/prepare-windows-docker.ps1" -AllowDownload:$AllowDownload | Out-Null
    Initialize-Nsis
    Invoke-Checked node.exe @('scripts/verify-installer-removal.mjs')
    Invoke-Checked corepack.cmd @('pnpm', 'run', 'check')
    Invoke-Checked corepack.cmd @('pnpm', 'run', 'build')
    Invoke-Checked node.exe @('scripts/verify-license-inventory.mjs')
    Invoke-Checked node.exe @('scripts/verify-compose-config.mjs')
    $windowsPowerShell = Join-Path $env:SystemRoot 'System32/WindowsPowerShell/v1.0/powershell.exe'
    $windowsCheck = @('-NoProfile', '-NonInteractive', '-File', 'scripts/check-windows.ps1', '-Offline')
    if ($UseSystemRust) { $windowsCheck += '-UseSystemRust' }
    Invoke-Checked $windowsPowerShell $windowsCheck
    & "$PSScriptRoot/build-cli.ps1" -UseSystemRust:$UseSystemRust
    Invoke-Checked corepack.cmd @('pnpm', 'run', 'desktop:build', '--ci', '--', '--locked', '--offline')

    $receiptPath = Join-Path $output 'build-receipt.json'
    $artifacts = foreach ($name in @('dockslate.exe', 'docker.exe')) {
        $file = Get-Item -LiteralPath (Join-Path $target "release/$name")
        if ($file.VersionInfo.ProductVersion -cne $version) { throw "Unexpected product version: $name" }
        [ordered]@{ name = $name; bytes = $file.Length; sha256 = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash }
    }
    $receipt = [ordered]@{
        version = $version; sourceCommit = $sourceCommit; worktreeModified = ($workingChanges.Count -gt 0); generatedAt = [DateTime]::UtcNow.ToString('o')
        artifacts = @($artifacts); toolPins = $toolPins
        checks = @{ windowsReleaseBuildExit = 0; rustCheckExit = 0; frontendBuildExit = 0; latestNativeFlowExecuted = $false }
    }
    [IO.File]::WriteAllText($receiptPath, ($receipt | ConvertTo-Json -Depth 6), [Text.UTF8Encoding]::new($false))
    & "$PSScriptRoot/build-installer.ps1" -SkipBuild -UseSystemRust:$UseSystemRust
    Copy-Item -LiteralPath (Join-Path $target "release/bundle/nsis/$installer") -Destination (Join-Path $output $installer)
    [IO.Compression.ZipFile]::CreateFromDirectory((Join-Path $root 'licenses'), (Join-Path $output $legal), [IO.Compression.CompressionLevel]::Optimal, $false)
    & "$PSScriptRoot/package-local.ps1" -OutputDirectory ($output.Substring($rootPrefix.Length)) -BuildReceipt $receiptPath
    [ordered]@{ version = $version; directory = $output; files = @(Get-VerifiedFiles); buildReceipt = $receiptPath } | ConvertTo-Json -Depth 4
} finally {
    if ($rustEnvironment) { Restore-DockSlateRustEnvironment $rustEnvironment }
    foreach ($name in $savedVariables.Keys) { [Environment]::SetEnvironmentVariable($name, $savedVariables[$name], 'Process') }
    Pop-Location
}
