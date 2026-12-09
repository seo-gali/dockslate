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

if ($request.operation -ne 'inventory') {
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
$firewallAvailable = $true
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
    $profiles = @(Get-NetConnectionProfile | ForEach-Object {
        $name = if ($_.NetworkCategory -eq 'DomainAuthenticated') { 'Domain' } else { "$($_.NetworkCategory)" }
        [pscustomobject]@{ interfaceIndex = $_.InterfaceIndex; name = $name }
    })
    $policies = @(Get-NetFirewallProfile -PolicyStore ActiveStore | ForEach-Object {
        [pscustomobject]@{ name = $_.Name; enabled = "$($_.Enabled)" -eq 'True'; defaultBlock = "$($_.DefaultInboundAction)" -eq 'Block'; blockAll = "$($_.AllowInboundRules)" -eq 'False' }
    })
} catch { $firewallAvailable = $false }
[pscustomobject]@{
    elevated = $admin; addresses = $addresses; listeners = $listeners; rules = $rules
    profiles = $profiles; policies = $policies; firewallAvailable = $firewallAvailable
} | ConvertTo-Json -Depth 4 -Compress
