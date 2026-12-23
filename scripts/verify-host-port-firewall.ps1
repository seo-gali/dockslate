param([string]$Report = '.analysis/host-port-firewall-e2e.json')
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$work = Join-Path (Join-Path $root '.analysis') ('firewall-e2e-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path (Join-Path $work 'src') | Out-Null
$utf8 = [Text.UTF8Encoding]::new($false)

try {
    $request = [pscustomobject]@{ operation = 'diagnose'; program = 'C:\DockSlate\DockSlate.exe' }
    function New-FixtureRule($name, $action, $profile, $program, $protocol, $address, $ports, $remote = 'Any', $source = 'Local') {
        [pscustomobject]@{
            InstanceID = $name; InterfaceAlias = 'Any'; InterfaceType = 'Any'; Service = 'Any'; Authentication = 'NotRequired'; OverrideBlockRules = 'False'
            Name = $name; DisplayName = $name; Action = $action; Profile = $profile; PolicyStoreSourceType = $source
            Program = $program; Protocol = $protocol; LocalAddress = $address; LocalPort = $ports; RemoteAddress = $remote
        }
    }
    function Get-NetFirewallRule($PolicyStore, $Enabled, $Direction, [switch]$TracePolicyStore) {
        if ($PolicyStore -ne 'ActiveStore' -or $Enabled -ne 'True' -or $Direction -ne 'Inbound' -or !$TracePolicyStore) {
            throw 'Active inbound rules were not requested.'
        }
        New-FixtureRule 'private-allow' 'Allow' 'Private' 'Any' 'TCP' 'Any' '18443'
        New-FixtureRule 'private-block' 'Block' 'Private' 'c:\DOCKSLATE\DockSlate.exe' '6' '192.0.2.0/24' '18440-18449' 'Any' 'GroupPolicy'
        New-FixtureRule 'public-block' 'Block' 'Public' 'Any' 'Any' '192.0.2.8-192.0.2.12' '18443'
        New-FixtureRule 'scoped-block' 'Block' 'Private' 'Any' 'TCP' 'Any' '18444' '198.51.100.0/24'
        New-FixtureRule 'foreign-program' 'Block' 'Any' 'C:\Other.exe' 'TCP' 'Any' '18443'
        New-FixtureRule 'foreign-protocol' 'Block' 'Any' 'Any' 'UDP' 'Any' '18443'
    }
    $fixtures = @(Get-NetFirewallRule -PolicyStore ActiveStore -Enabled True -Direction Inbound -TracePolicyStore)
    function Get-FixtureFilters($store, $rows) {
        if ($store) { $fixtures | Sort-Object InstanceID -Descending } else { $rows }
    }
    function Get-NetFirewallApplicationFilter($PolicyStore) { Get-FixtureFilters $PolicyStore @($input) }
    function Get-NetFirewallPortFilter($PolicyStore) { Get-FixtureFilters $PolicyStore @($input) }
    function Get-NetFirewallAddressFilter($PolicyStore) { Get-FixtureFilters $PolicyStore @($input) }
    function Get-NetFirewallInterfaceFilter($PolicyStore) { Get-FixtureFilters $PolicyStore @($input) }
    function Get-NetFirewallInterfaceTypeFilter($PolicyStore) { Get-FixtureFilters $PolicyStore @($input) }
    function Get-NetFirewallServiceFilter($PolicyStore) { Get-FixtureFilters $PolicyStore @($input) }
    function Get-NetFirewallSecurityFilter($PolicyStore) { Get-FixtureFilters $PolicyStore @($input) }
    function New-NetFirewallRule { throw 'Firewall mutation attempted.' }
    function Remove-NetFirewallRule { throw 'Firewall mutation attempted.' }

    $inbound = & (Join-Path $root 'src-tauri/scripts/host-ports.ps1')
    [IO.File]::WriteAllText((Join-Path $work 'rules.json'), $inbound, $utf8)
    $request.operation = 'firewall'
    $groupName = 'DockSlate Host Port Publishing'
    $sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    $fixtures = @(foreach ($port in 18001..18006) {
        $name = "DockSlate-HostPort-$sid-192.0.2.10-$port"
        $program = if ($port -eq 18006) { 'C:\other.exe' } else { $request.program }
        $item = New-FixtureRule $name Allow Any $program TCP '192.0.2.10' $port
        $item | Add-Member -NotePropertyMembers @{
            Group = $groupName; Description = $name; Direction = 'Inbound'; EdgeTraversalPolicy = 'Block'; Enabled = 'True'
        }
        $item
    })
    $calls = [Collections.Generic.List[string]]::new()
    function Get-NetFirewallRule($PolicyStore, $Group) {
        if ($Group -ne $groupName) { throw 'Missing group filter.' }
        $calls.Add($PolicyStore)
        if ($PolicyStore -eq 'ActiveStore') { $fixtures[1] } else { $fixtures }
    }
    function Get-NetConnectionProfile {}
    function Get-NetFirewallProfile {}
    $managed = & (Join-Path $root 'src-tauri/scripts/host-ports.ps1') | ConvertFrom-Json
    if ($managed.rules.Count -ne 5 -or ($calls -join ',') -ne 'PersistentStore,ActiveStore' -or
        (@($managed.rules | Where-Object active).port -join ',') -ne '18002') {
        throw 'Managed rule batching, scope or active status mismatch.'
    }
    $projectLock = Join-Path $root 'src-tauri/Cargo.lock'
    Copy-Item -LiteralPath $projectLock -Destination (Join-Path $work 'Cargo.lock')
    $lock = Get-Content -LiteralPath $projectLock -Raw
    function Get-LockedVersion($name) {
        $match = [regex]::Match($lock, '(?m)^name = "' + [regex]::Escape($name) + '"\r?\nversion = "([0-9.]+)"')
        if (!$match.Success) { throw "Lock entry not found: $name" }
        $match.Groups[1].Value
    }
    $manifest = @"
[package]
name = "dockslate-firewall-e2e"
version = "0.0.0"
edition = "2024"
[dependencies]
serde = { version = "=$(Get-LockedVersion serde)", features = ["derive"] }
serde_json = "=$(Get-LockedVersion serde_json)"
"@
    [IO.File]::WriteAllText((Join-Path $work 'Cargo.toml'), $manifest, $utf8)
    Copy-Item -LiteralPath (Join-Path $root 'src-tauri/src/host_port_firewall.rs') -Destination (Join-Path $work 'src/firewall.rs')
    $driver = @'
mod firewall;
use firewall::{InboundRules, Interface, Inventory};
use serde_json::{json, from_value};

fn main() {
    let inbound: InboundRules = serde_json::from_str(include_str!("../rules.json")).unwrap();
    let policy = |name: &str, enabled: bool, block_all: bool, local_rules: bool| json!({
        "name": name, "enabled": enabled, "blockAll": block_all, "defaultBlock": true,
        "defaultAllow": false, "localRulesAllowed": local_rules, "disabledInterfaces": []
    });
    let inventory = |rules, public, private| -> Inventory {
        from_value(json!({"rules": rules, "policies": [private, public],
            "profiles": [{"interfaceIndex": 1,"name":"Private"},{"interfaceIndex": 2,"name":"Public"}]})).unwrap()
    };
    let lan = |address, index| -> Interface {
        from_value(json!({"address": address, "name": "Ethernet", "interfaceIndex": index})).unwrap()
    };
    let private = lan("192.0.2.10", 1);
    let public = lan("192.0.2.10", 2);
    let different = lan("198.51.100.1", 1);
    let normal = inventory(json!([]), policy("Public", true, false, true), policy("Private", true, false, true));
    let (status, profile, matched) = normal.assess(&private, 18443, Some(&inbound));
    assert_eq!((status, profile, matched.len()), ("ruleConflict", Some("Private"), 2));
    assert!(matched.iter().any(|entry| entry["rule"]["name"] == "private-block" && entry["rule"]["source"] == "GroupPolicy"));
    assert_eq!(normal.assess(&public, 18443, Some(&inbound)).0, "ruleBlocked");
    assert_eq!(normal.assess(&different, 18443, Some(&inbound)).0, "externalAllow");
    assert_eq!(normal.assess(&private, 18450, Some(&inbound)).0, "defaultBlock");
    assert!(normal.assess(&private, 18444, Some(&inbound)).2.iter().any(|rule| rule["conditional"] == true));
    assert_eq!(normal.assess(&private, 18443, None).0, "unknown");
    let approved = json!([{"address":"192.0.2.10","port":18443,"active":true}]);
    let blocked = inventory(approved.clone(), policy("Public", true, true, true), policy("Private", true, false, true));
    assert_eq!(blocked.assess(&private, 18443, Some(&inbound)).0, "ruleConflict");
    assert_eq!(blocked.assess(&public, 18443, Some(&inbound)).0, "policyBlock");
    let organization = inventory(approved, policy("Public", false, false, true), policy("Private", true, false, false));
    assert_eq!(organization.assess(&private, 18443, Some(&inbound)).0, "ruleBlocked");
    assert_eq!(organization.assess(&public, 18443, Some(&inbound)).0, "disabled");
    println!("10 firewall inventory and diagnosis scenarios passed");
}
'@
    [IO.File]::WriteAllText((Join-Path $work 'src/main.rs'), $driver, $utf8)
    cargo +stable run --offline --quiet --config 'build.incremental=false' --manifest-path (Join-Path $work 'Cargo.toml')
    if ($LASTEXITCODE -ne 0) { throw 'Firewall diagnostic fixture failed.' }
    $result = [ordered]@{ passed = $true; scenarios = 11; managedRules = 5; ruleQueries = $calls.Count; input = 'isolated Windows firewall cmdlet fixtures'; changedFirewall = $false }
    $json = $result | ConvertTo-Json
    [IO.File]::WriteAllText([IO.Path]::GetFullPath($Report), $json + [Environment]::NewLine, $utf8)
    $json
} finally {
    $resolved = (Resolve-Path -LiteralPath $work).Path
    $prefix = (Resolve-Path -LiteralPath (Join-Path $root '.analysis')).Path + [IO.Path]::DirectorySeparatorChar
    if ($resolved.StartsWith($prefix + 'firewall-e2e-', [StringComparison]::OrdinalIgnoreCase)) {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
