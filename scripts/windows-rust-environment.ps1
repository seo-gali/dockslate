function Restore-DockSlateRustEnvironment {
    param([hashtable]$SavedEnvironment)

    foreach ($name in $SavedEnvironment.Keys) {
        $value = $SavedEnvironment[$name]
        if ($null -eq $value) {
            Remove-Item -LiteralPath "Env:$name" -ErrorAction SilentlyContinue
        } else {
            [Environment]::SetEnvironmentVariable($name, $value, 'Process')
        }
    }
}

function Initialize-DockSlateRustEnvironment {
    param(
        [string]$ProjectRoot,
        [switch]$UseSystemRust
    )

    $saved = @{}
    foreach ($name in @('PATH', 'CARGO_HOME', 'RUSTUP_HOME', 'RUSTUP_TOOLCHAIN', 'RUSTC', 'RUSTDOC')) {
        $saved[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
    }
    $projectCargoHome = Join-Path $ProjectRoot '.tools\cargo'
    $projectRustupHome = Join-Path $ProjectRoot '.tools\rustup'
    $projectBin = Join-Path $projectCargoHome 'bin'
    try {
        if ($UseSystemRust) {
            $env:PATH = ($env:PATH -split ';' | Where-Object {
                $_.Trim('"').Replace('/', '\').TrimEnd('\') -ine $projectBin
            }) -join ';'
            if ($env:CARGO_HOME -and $env:CARGO_HOME.Replace('/', '\').TrimEnd('\') -ieq $projectCargoHome) {
                [Environment]::SetEnvironmentVariable('CARGO_HOME', $null, 'Process')
            }
            if ($env:RUSTUP_HOME -and $env:RUSTUP_HOME.Replace('/', '\').TrimEnd('\') -ieq $projectRustupHome) {
                [Environment]::SetEnvironmentVariable('RUSTUP_HOME', $null, 'Process')
            }
            $rustup = Get-Command rustup.exe -CommandType Application -ErrorAction SilentlyContinue
            if ($rustup) {
                $toolchain = 'stable-x86_64-pc-windows-msvc'
                $toolchains = & $rustup.Source toolchain list
                if ($LASTEXITCODE -ne 0 -or !($toolchains -match ('^' + $toolchain + '(?:\s|$)'))) {
                    throw 'The system Rust MSVC stable toolchain must already be installed.'
                }
                $cargo = & $rustup.Source which --toolchain $toolchain cargo
                if ($LASTEXITCODE -ne 0 -or !$cargo -or !(Test-Path -LiteralPath $cargo -PathType Leaf)) {
                    throw 'The installed system Rust MSVC Cargo executable could not be resolved.'
                }
                $systemBin = Split-Path -Parent $cargo
                $env:PATH = $systemBin + ';' + $env:PATH
                $env:RUSTUP_TOOLCHAIN = $toolchain
                $env:RUSTC = Join-Path $systemBin 'rustc.exe'
                $env:RUSTDOC = Join-Path $systemBin 'rustdoc.exe'
            }
        } elseif (Test-Path -LiteralPath (Join-Path $projectBin 'cargo.exe') -PathType Leaf) {
            $env:CARGO_HOME = $projectCargoHome
            $env:RUSTUP_HOME = $projectRustupHome
            $env:PATH = $projectBin + ';' + $env:PATH
        }
        if (!(Get-Command cargo.exe -CommandType Application -ErrorAction SilentlyContinue)) {
            throw 'Existing Rust MSVC tools are required. No Rust toolchain download was attempted.'
        }
        return $saved
    } catch {
        Restore-DockSlateRustEnvironment $saved
        throw
    }
}
