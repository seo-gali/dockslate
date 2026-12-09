param([switch]$UseSystemRust)

$ErrorActionPreference = 'Stop'
$projectRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
& (Join-Path $PSScriptRoot 'prepare-windows-docker.ps1') | Out-Null
. "$PSScriptRoot/windows-rust-environment.ps1"

Push-Location -LiteralPath $projectRoot
$rustEnvironment = $null
try {
    $rustEnvironment = Initialize-DockSlateRustEnvironment -ProjectRoot $projectRoot -UseSystemRust:$UseSystemRust
    & cargo.exe build --manifest-path src-tauri/Cargo.toml --bin docker --release --locked --offline
    if ($LASTEXITCODE -ne 0) { throw "DockSlate CLI build failed (exit $LASTEXITCODE)." }
    $binary = Join-Path $projectRoot 'src-tauri\target\release\docker.exe'
    $item = Get-Item -LiteralPath $binary
    [pscustomobject]@{ path = $item.FullName; bytes = $item.Length; sha256 = (Get-FileHash -LiteralPath $binary -Algorithm SHA256).Hash; launched = $false } | ConvertTo-Json
} finally {
    if ($rustEnvironment) { Restore-DockSlateRustEnvironment $rustEnvironment }
    Pop-Location
}
