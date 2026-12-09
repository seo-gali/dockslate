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

function Test-EndpointRule($rule, $address, $port) {
    $app = $rule | Get-NetFirewallApplicationFilter
    $addresses = $rule | Get-NetFirewallAddressFilter
    $ports = $rule | Get-NetFirewallPortFilter
    $localAddress = @($addresses.LocalAddress)
    $localPort = @($ports.LocalPort)
    $rule.Group -eq $group -and $rule.Description -eq $rule.Name -and
        $rule.Direction -eq 'Inbound' -and $rule.Action -eq 'Allow' -and
        $rule.Profile -eq 'Any' -and $rule.EdgeTraversalPolicy -eq 'Block' -and
        $app.Program -eq $request.program -and "$($ports.Protocol)" -in @('TCP', '6') -and
        $localAddress.Count -eq 1 -and $localAddress[0] -in @($address, "$address/32") -and
        $localPort.Count -eq 1 -and $localPort[0] -eq "$port"
}


function Get-ProgramPath([string]$value) {
    $path = [Environment]::ExpandEnvironmentVariables($value.Trim().Trim('"')).Replace('/', '\')
    if ($path.StartsWith('\??\')) { $path = $path.Substring(4) }
    if ($path.StartsWith('\\?\')) { $path = $path.Substring(4) }
    $path
}

function Get-ActiveInboundRules {
    $program = Get-ProgramPath $request.program
    $rules = Get-NetFirewallRule -PolicyStore ActiveStore -TracePolicyStore -Enabled True -Direction Inbound
    foreach ($rule in $rules) {
        if ($rule.Action -notin @('Allow', 'Block')) { continue }
        $app = $rule | Get-NetFirewallApplicationFilter
        if ($app.Package -and $app.Package -ne 'Any') { continue }
        if ($app.Program -and $app.Program -ne 'Any' -and (Get-ProgramPath $app.Program) -ne $program) { continue }
        $ports = $rule | Get-NetFirewallPortFilter
        if ("$($ports.Protocol)" -notin @('TCP', '6', 'Any', '256')) { continue }
        $service = $rule | Get-NetFirewallServiceFilter
        if ($service.Service -and $service.Service -ne 'Any') { continue }
        $addresses = $rule | Get-NetFirewallAddressFilter
        $interfaces = $rule | Get-NetFirewallInterfaceFilter
        $interfaceTypes = $rule | Get-NetFirewallInterfaceTypeFilter
        $security = $rule | Get-NetFirewallSecurityFilter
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

if ($request.operation -ne 'inventory') {
    if ($request.operation -notin @('allow', 'remove')) { throw 'Invalid firewall operation.' }
    if (!$admin) { throw 'Administrator privileges are required.' }
    $address = [Net.IPAddress]::Parse($request.address)
    $port = [int]$request.port
    if ($address.AddressFamily -ne 'InterNetwork' -or [Net.IPAddress]::IsLoopback($address) -or
        $address.Equals([Net.IPAddress]::Any) -or $port -lt 1 -or $port -gt 65535) { throw 'Invalid firewall endpoint.' }
    $name = "$prefix$address-$port"
    $existing = @(Get-ManagedRules | Where-Object Name -eq $name)
    if ($existing.Count -gt 1 -or ($existing.Count -eq 1 -and !(Test-EndpointRule $existing[0] "$address" $port))) {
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

$adapters = @(Get-NetIPInterface -AddressFamily IPv4 | Where-Object ConnectionState -eq 'Connected')
$addresses = @(Get-NetIPAddress -AddressFamily IPv4 -AddressState Preferred | Where-Object { $_.InterfaceIndex -in $adapters.InterfaceIndex } | ForEach-Object {
    [pscustomobject]@{ address = $_.IPAddress; name = $_.InterfaceAlias; interfaceIndex = $_.InterfaceIndex }
})
$listeners = @(Get-NetTCPConnection -State Listen | ForEach-Object {
    [pscustomobject]@{ address = $_.LocalAddress; port = [int]$_.LocalPort; pid = [int]$_.OwningProcess }
})
$rules = @()
$policies = @()
$profiles = @()
try {
    $rules = @(Get-ManagedRules | ForEach-Object {
        if ($_.Name -match ('^' + [regex]::Escape($prefix) + '([0-9.]+)-([0-9]+)$')) {
            $address = $Matches[1]
            $port = [int]$Matches[2]
            if (Test-EndpointRule $_ $address $port) {
                $active = $false
                try {
                    $active = @(Get-NetFirewallRule -PolicyStore ActiveStore -Name $_.Name -ErrorAction Stop |
                        Where-Object { $_.PolicyStoreSourceType -eq 'Local' -and $_.Enabled -eq 'True' }).Count -gt 0
                } catch { if ($_.CategoryInfo.Category -ne 'ObjectNotFound') { throw } }
                [pscustomobject]@{ address = $address; port = $port; active = $active }
            }
        }
    })
} catch { $rules = @() }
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
[pscustomobject]@{
    elevated = $admin; addresses = $addresses; listeners = $listeners; rules = $rules
    profiles = $profiles; policies = $policies
} | ConvertTo-Json -Depth 4 -Compress
