$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$admin = ([Security.Principal.WindowsPrincipal]::new($identity)).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
$group = 'DockSlate Host Port Publishing'
$prefix = "DockSlate-HostPort-$($identity.User.Value)-"

function Get-ManagedRules {
    try { Get-NetFirewallRule -PolicyStore PersistentStore -Group $group -ErrorAction Stop }
    catch { if ($_.CategoryInfo.Category -ne 'ObjectNotFound') { throw } }
}

function Test-EndpointRule($rule, $address, $port, $app, $addresses, $ports) {
    $localAddress = @($addresses.LocalAddress)
    $localPort = @($ports.LocalPort)
    $rule.Group -eq $group -and $rule.Description -eq $rule.Name -and
        $rule.Direction -eq 'Inbound' -and $rule.Action -eq 'Allow' -and
        $rule.Profile -eq 'Any' -and $rule.EdgeTraversalPolicy -eq 'Block' -and
        $app.Program -eq $request.program -and "$($ports.Protocol)" -in @('TCP', '6') -and
        $localAddress.Count -eq 1 -and $localAddress[0] -in @($address, "$address/32") -and
        $localPort.Count -eq 1 -and $localPort[0] -eq "$port"
}


function Test-SingleEndpoint($rule, $address, $port) {
    Test-EndpointRule $rule $address $port ($rule | Get-NetFirewallApplicationFilter) ($rule | Get-NetFirewallAddressFilter) ($rule | Get-NetFirewallPortFilter)
}

function Get-FilterIndex($rules, $kind, $store) {
    $command = "Get-NetFirewall${kind}Filter"
    $index = @{}
    if (!$rules.Count) { return $index }
    $filters = if ($admin -or $kind -in @('Application','Service','Security')) {
        & $command -PolicyStore $store
    } else {
        $rules | & $command
    }
    foreach ($item in $filters) {
        $id = $item.InstanceID
        if (!$id -or $index.ContainsKey($id)) { throw 'Ambiguous firewall filter identity.' }
        $index[$id] = $item
    }
    foreach ($rule in $rules) {
        if (!$index.ContainsKey($rule.InstanceID)) { throw 'Incomplete firewall filter inventory.' }
    }
    $index
}

function Get-OwnedEndpoints {
    $pattern = '^' + [regex]::Escape($prefix) + '([0-9.]+)-([0-9]+)$'
    $managed = @(Get-ManagedRules | Where-Object { $_.Name -match $pattern })
    if (!$managed.Count) { return }
    $apps = Get-FilterIndex $managed Application PersistentStore
    $addresses = Get-FilterIndex $managed Address PersistentStore
    $ports = Get-FilterIndex $managed Port PersistentStore
    foreach ($rule in $managed) {
        $id = $rule.InstanceID
        if ($rule.Name -notmatch $pattern) { continue }
        $address = $Matches[1]
        $port = [int]$Matches[2]
        if (Test-EndpointRule $rule $address $port $apps[$id] $addresses[$id] $ports[$id]) {
            [pscustomobject]@{ rule = $rule; address = $address; port = $port }
        }
    }
}

function Get-ProgramPath([string]$value) {
    $path = [Environment]::ExpandEnvironmentVariables($value.Trim().Trim('"')).Replace('/', '\')
    if ($path.StartsWith('\??\')) { $path = $path.Substring(4) }
    if ($path.StartsWith('\\?\')) { $path = $path.Substring(4) }
    $path
}

function Get-ActiveInboundRules {
    $program = Get-ProgramPath $request.program
    $store = 'ActiveStore'
    $rules = @(Get-NetFirewallRule -PolicyStore ActiveStore -TracePolicyStore -Enabled True -Direction Inbound |
        Where-Object { $_.Action -in @('Allow', 'Block') })
    $apps = Get-FilterIndex $rules Application $store
    $services = Get-FilterIndex $rules Service $store
    $rules = @(foreach ($rule in $rules) {
        $app = $apps[$rule.InstanceID]
        $service = $services[$rule.InstanceID]
        if ($app.Package -and $app.Package -ne 'Any') { continue }
        if ($app.Program -and $app.Program -ne 'Any' -and (Get-ProgramPath $app.Program) -ne $program) { continue }
        if ($service.Service -and $service.Service -ne 'Any') { continue }
        $rule
    })
    $portIndex = Get-FilterIndex $rules Port $store
    $rules = @($rules | Where-Object { "$($portIndex[$_.InstanceID].Protocol)" -in @('TCP', '6', 'Any', '256') })
    $addressIndex = Get-FilterIndex $rules Address $store
    $interfaceIndex = Get-FilterIndex $rules Interface $store
    $typeIndex = Get-FilterIndex $rules InterfaceType $store
    $securityIndex = Get-FilterIndex $rules Security $store
    foreach ($rule in $rules) {
        $id = $rule.InstanceID
        $app = $apps[$id]
        $ports = $portIndex[$id]
        $addresses = $addressIndex[$id]
        $interfaces = $interfaceIndex[$id]
        $interfaceTypes = $typeIndex[$id]
        $security = $securityIndex[$id]
        $scoped = @($ports.RemotePort | Where-Object { $_ -and $_ -ne 'Any' }).Count -gt 0 -or
            @($addresses.RemoteAddress | Where-Object { $_ -and $_ -ne 'Any' }).Count -gt 0 -or
            @($interfaceTypes.InterfaceType | Where-Object { $_ -and $_ -ne 'Any' }).Count -gt 0 -or
            @($security.LocalUser, $security.RemoteUser, $security.RemoteMachine, $rule.PolicyAppId |
                Where-Object { $_ -and $_ -ne 'Any' }).Count -gt 0 -or
            ($security.Authentication -and $security.Authentication -ne 'NotRequired')
        [pscustomobject]@{
            name = [string]$rule.Name; displayName = [string]$rule.DisplayName; source = [string]$rule.PolicyStoreSourceType
            action = [string]$rule.Action; profiles = @("$($rule.Profile)" -split '\s*,\s*')
            program = [string]$app.Program; protocol = [string]$ports.Protocol
            localAddresses = @($addresses.LocalAddress | Where-Object { $_ })
            localPorts = @($ports.LocalPort | Where-Object { $_ })
            remoteAddresses = @($addresses.RemoteAddress | Where-Object { $_ })
            remotePorts = @($ports.RemotePort | Where-Object { $_ })
            interfaceAliases = @($interfaces.InterfaceAlias | Where-Object { $_ })
            scoped = [bool]$scoped
            authenticatedBypass = "$($security.OverrideBlockRules)" -eq 'True' -and
                $security.Authentication -and $security.Authentication -ne 'NotRequired'
        }
    }
}

if ($request.operation -eq 'diagnose') {
    [pscustomobject]@{ rules = @(Get-ActiveInboundRules) } | ConvertTo-Json -Depth 5 -Compress
    return
}

if ($request.operation -eq 'cleanup') {
    $owned = @(Get-OwnedEndpoints)
    if ($owned.Count -and !$admin) { throw 'Administrator privileges are required to remove owned rules.' }
    foreach ($item in $owned) {
        $current = @(Get-NetFirewallRule -PolicyStore PersistentStore -Name $item.rule.Name)
        if ($current.Count -ne 1 -or !(Test-SingleEndpoint $current[0] $item.address $item.port)) {
            throw 'Firewall rule ownership changed.'
        }
        $current[0] | Remove-NetFirewallRule
    }
    if (@(Get-OwnedEndpoints).Count) { throw 'Owned firewall rules remain.' }
    '{"ok":true}'
    return
}

if ($request.operation -eq 'inventory') {
    $adapters = @(Get-NetIPInterface -AddressFamily IPv4 | Where-Object ConnectionState -eq 'Connected')
    $addresses = @(Get-NetIPAddress -AddressFamily IPv4 -AddressState Preferred | Where-Object { $_.InterfaceIndex -in $adapters.InterfaceIndex } | ForEach-Object {
        [pscustomobject]@{ address = $_.IPAddress; name = $_.InterfaceAlias; interfaceIndex = $_.InterfaceIndex }
    })
    $listeners = @(Get-NetTCPConnection -State Listen | ForEach-Object {
        [pscustomobject]@{ address = $_.LocalAddress; port = [int]$_.LocalPort; pid = [int]$_.OwningProcess }
    })
    [pscustomobject]@{ elevated = $admin; addresses = $addresses; listeners = $listeners } | ConvertTo-Json -Depth 4 -Compress
    return
}

if ($request.operation -ne 'firewall') {
    if ($request.operation -notin @('allow', 'remove')) { throw 'Invalid firewall operation.' }
    if (!$admin) { throw 'Administrator privileges are required.' }
    $address = [Net.IPAddress]::Parse($request.address)
    $port = [int]$request.port
    if ($address.AddressFamily -ne 'InterNetwork' -or [Net.IPAddress]::IsLoopback($address) -or
        $address.Equals([Net.IPAddress]::Any) -or $port -lt 1 -or $port -gt 65535) { throw 'Invalid firewall endpoint.' }
    $name = "$prefix$address-$port"
    $existing = @(Get-ManagedRules | Where-Object Name -eq $name)
    if ($existing.Count -gt 1 -or ($existing.Count -eq 1 -and !(Test-SingleEndpoint $existing[0] "$address" $port))) {
        throw 'Firewall rule ownership could not be verified.'
    }
    if ($request.operation -eq 'allow' -and $existing.Count -eq 0) {
        $settings = @{
            PolicyStore = 'PersistentStore'; Name = $name; DisplayName = "DockSlate TCP $($address):$port"
            Description = $name; Group = $group; Enabled = 'True'; Profile = 'Any'; Direction = 'Inbound'; Action = 'Allow'
            EdgeTraversalPolicy = 'Block'; Program = $request.program; Protocol = 'TCP'; LocalAddress = "$address"; LocalPort = "$port"
        }
        New-NetFirewallRule @settings | Out-Null
    } elseif ($request.operation -eq 'remove' -and $existing.Count -eq 1) {
        $existing[0] | Remove-NetFirewallRule
    }
    '{"ok":true}'
    return
}

$owned = @(Get-OwnedEndpoints)
$active = @{}
if ($owned.Count) {
    try {
        Get-NetFirewallRule -PolicyStore ActiveStore -Group $group -ErrorAction Stop | Where-Object {
            $_.PolicyStoreSourceType -eq 'Local' -and $_.Enabled -eq 'True'
        } | ForEach-Object { $active[$_.Name] = $true }
    } catch { if ($_.CategoryInfo.Category -ne 'ObjectNotFound') { throw } }
}
$rules = @(foreach ($item in $owned) {
    [pscustomobject]@{ address = $item.address; port = $item.port; active = $active.ContainsKey($item.rule.Name) }
})
try {
    $profiles = @(Get-NetConnectionProfile | ForEach-Object {
        $name = if ($_.NetworkCategory -eq 'DomainAuthenticated') { 'Domain' } else { "$($_.NetworkCategory)" }
        [pscustomobject]@{ interfaceIndex = $_.InterfaceIndex; name = $name }
    })
} catch { $profiles = @() }
try {
    $policies = @(Get-NetFirewallProfile -PolicyStore ActiveStore | ForEach-Object {
        [pscustomobject]@{
            name = $_.Name; enabled = "$($_.Enabled)" -eq 'True'
            disabledInterfaces = @($_.DisabledInterfaceAliases | Where-Object { $_ })
            defaultBlock = "$($_.DefaultInboundAction)" -eq 'Block'
            defaultAllow = "$($_.DefaultInboundAction)" -eq 'Allow'
            blockAll = "$($_.AllowInboundRules)" -eq 'False'
            localRulesAllowed = "$($_.AllowLocalFirewallRules)" -ne 'False'
        }
    })
} catch { $policies = @() }
[pscustomobject]@{ rules = $rules; profiles = $profiles; policies = $policies } | ConvertTo-Json -Depth 4 -Compress
