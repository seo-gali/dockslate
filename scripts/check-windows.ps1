param([switch]$Offline, [switch]$UseSystemRust)
$ErrorActionPreference='Stop'
$checkRoot=[IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$previousLocation=Get-Location
. "$PSScriptRoot/windows-rust-environment.ps1"
$rustEnvironment=$null
$fixture=Join-Path $checkRoot ('.analysis\process-check-'+[guid]::NewGuid().ToString('N'))
try{
 Set-Location -LiteralPath $checkRoot
 $rustEnvironment=Initialize-DockSlateRustEnvironment -ProjectRoot $checkRoot -UseSystemRust:$UseSystemRust
 & cargo.exe check --locked $(if($Offline){'--offline'}) --manifest-path src-tauri/Cargo.toml
 if($LASTEXITCODE -ne 0){throw 'Locked Rust source check failed.'}
 & cargo.exe test --locked $(if($Offline){'--offline'}) --manifest-path src-tauri/Cargo.toml -- --test-threads=1
 if($LASTEXITCODE -ne 0){throw 'Native security boundary checks failed.'}
 & (Join-Path $checkRoot 'scripts\verify-installer-path.ps1')
 if($LASTEXITCODE -ne 0){throw 'Installer PATH verification failed.'}
 & (Join-Path $checkRoot 'scripts\verify-wsl-disk-ownership.ps1')
 if($LASTEXITCODE -ne 0){throw 'WSL disk ownership verification failed.'}
 $null=New-Item -ItemType Directory -Path $fixture
 $exe=Join-Path $fixture 'verify-process.exe'
 & rustc.exe --edition=2021 scripts/verify-process.rs -o $exe
 if($LASTEXITCODE -ne 0){throw 'Process verification compilation failed.'}
 & $exe $fixture
 if($LASTEXITCODE -ne 0){throw 'Process verification failed.'}
}finally{
 if($rustEnvironment){Restore-DockSlateRustEnvironment $rustEnvironment}
 Set-Location -LiteralPath $previousLocation
 if(Test-Path -LiteralPath $fixture){
  $target=[IO.Path]::GetFullPath($fixture)
  if([IO.Path]::GetDirectoryName($target) -cne (Join-Path $checkRoot '.analysis')){throw 'Invalid fixture cleanup target.'}
  if(@(Get-ChildItem -LiteralPath $target -Recurse -Force|Where-Object{$_.Attributes -band [IO.FileAttributes]::ReparsePoint}).Count){throw 'Fixture contains a reparse point.'}
  Remove-Item -LiteralPath $target -Recurse -Force
 }
}
