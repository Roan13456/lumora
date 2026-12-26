<#
.SYNOPSIS
  Lumora hardware probe (Windows) - identifies the laptop's RGB controller.
.DESCRIPTION
  READ-ONLY. It lists PnP devices, computer model info and WMI class
  definitions. By default it calls no firmware method, writes to no device and
  uses no network. Serial numbers and UUIDs are not collected.

  -QueryFirmware additionally asks the Clevo firmware for its keyboard type by
  calling two "get" commands (0x0D specs, 0x52 features), the same ones the
  Linux driver uses for detection. They change nothing, but they do execute
  firmware code, so this is off unless you ask for it. Needs administrator.

  Run:  powershell -ExecutionPolicy Bypass -File probe-windows.ps1
#>
[CmdletBinding()]
param(
  [string]$Output = "lumora-probe.json",
  [switch]$QueryFirmware
)
Set-StrictMode -Version 2
$ErrorActionPreference = 'Stop'

function Try-Get([scriptblock]$Block) { try { & $Block } catch { $null } }

$known = @{
  '048D:CE00' = 'ITE 8291 keyboard (REV_0002: 4 zones, otherwise per-key)'
  '048D:6004' = 'ITE 8291 keyboard, per-key'
  '048D:600A' = 'ITE 8291 keyboard, per-key'
  '048D:600B' = 'ITE 8291 keyboard, per-key (OpenRGB supported)'
  '048D:6010' = 'ITE 8291 light bar'
  '048D:7000' = 'ITE 8291 light bar'
  '048D:7001' = 'ITE 8291 light bar (OpenRGB supported)'
  '048D:8297' = 'ITE 8297 controller, 1 zone'
  '048D:8910' = 'ITE 829x keyboard, per-key (OpenRGB supported)'
  '0414:7A3F' = 'Aorus 17X keyboard (OpenRGB supported)'
  '0414:7A43' = 'Aorus 15BKF keyboard (OpenRGB supported)'
  '0414:8005' = 'Aorus 16X keyboard (OpenRGB supported)'
}
$clevoGuid = 'ABBC0F6D-8EA1-11D1-00A0-C90629100000'
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
  [Security.Principal.WindowsBuiltInRole]::Administrator)

$cs   = Try-Get { Get-CimInstance Win32_ComputerSystem }
$bb   = Try-Get { Get-CimInstance Win32_BaseBoard }
$bios = Try-Get { Get-CimInstance Win32_BIOS }
$cpu  = Try-Get { Get-CimInstance Win32_Processor | Select-Object -First 1 }
$os   = Try-Get { Get-CimInstance Win32_OperatingSystem }

# Hardware IDs only. Instance IDs can contain serial numbers, so they are left out.
$devices = @(Try-Get { Get-CimInstance Win32_PnPEntity } | Where-Object { $_ } | ForEach-Object {
  $ids = @($_.HardwareID | Where-Object { $_ })
  $joined = $ids -join ' '
  if ($joined -match 'VID_([0-9A-F]{4})&PID_([0-9A-F]{4})') {
    $id = ('{0}:{1}' -f $Matches[1], $Matches[2]).ToUpper()
    [pscustomobject]@{ id = $id; name = $_.Name; hardware_ids = $ids; service = $_.Service
      known_as = $known[$id]
      # Standard HID LampArray (Windows Dynamic Lighting) = usage page 0x59
      lamp_array = [bool]($joined -match 'UP:0059') }
  } elseif ($joined -match 'CLV0001|ITE\d{4}|GIGA\d{4}') {
    [pscustomobject]@{ id = $ids[0]; name = $_.Name; hardware_ids = $ids; service = $_.Service
      known_as = $(if ($joined -match 'CLV0001') { 'Clevo ACPI control device' } else { $null })
      lamp_array = $false }
  }
})

# WMI class *definitions* in root\WMI: names, GUIDs and method signatures.
$clevoClasses = @(); $vendorClasses = @()
$classes = @(Try-Get { Get-CimClass -Namespace root/WMI } | Where-Object { $_ })
foreach ($c in $classes) {
  $q = $c.CimClassQualifiers | Where-Object { $_.Name -eq 'guid' }
  if (-not $q) { continue }
  $guid = ([string]$q.Value).Trim('{', '}').ToUpper()
  $methods = @($c.CimClassMethods | ForEach-Object {
    $mid = $_.Qualifiers | Where-Object { $_.Name -eq 'WmiMethodId' }
    [pscustomobject]@{ name = $_.Name; id = $(if ($mid) { [int]$mid.Value } else { $null })
      params = @($_.Parameters | ForEach-Object { '{0}:{1}' -f $_.Name, $_.CimType }) } })
  $entry = [pscustomobject]@{ class = $c.CimClassName; guid = $guid; methods = $methods }
  if ($guid -like 'ABBC0F6?-8EA1-11D1-00A0-C90629100000') { $clevoClasses += $entry }
  elseif ($c.CimClassName -match 'GB_|Gigabyte|CLEVO|Lighting|Keyboard') { $vendorClasses += $entry }
}

$firmware = $null
if ($QueryFirmware) {
  if (-not $isAdmin) { Write-Warning '-QueryFirmware needs an administrator PowerShell; skipped.' }
  else {
    $firmware = @()
    $cls = $clevoClasses | Where-Object { $_.guid -eq $clevoGuid } | Select-Object -First 1
    if ($cls) {
      $inst = Try-Get { Get-CimInstance -Namespace root/WMI -ClassName $cls.class | Select-Object -First 1 }
      # Fixed allowlist of read commands. Never add "set" commands (0x27, 0x67, ...) here.
      foreach ($m in @($cls.methods | Where-Object { $_.id -in 0x0D, 0x52 })) {
        if (-not $inst) { break }
        $cdef = (Get-CimClass -Namespace root/WMI -ClassName $cls.class).CimClassMethods[$m.name]
        $callArgs = @{}
        foreach ($p in $cdef.Parameters) {
          if ($p.Qualifiers | Where-Object { $_.Name -eq 'In' }) { $callArgs[$p.Name] = [uint32]0 }
        }
        $res = try { Invoke-CimMethod -InputObject $inst -MethodName $m.name -Arguments $callArgs | Out-String } `
               catch { 'error: ' + $_.Exception.Message }
        $firmware += [pscustomobject]@{ method = $m.name; id = $m.id; result = ([string]$res).Trim() }
      }
    }
  }
}

$hits = @($devices | Where-Object { $_.known_as })
$lamps = @($devices | Where-Object { $_.lamp_array })
$clevoMethod = @($clevoClasses | Where-Object { $_.guid -eq $clevoGuid }).Count -gt 0
$clevoAcpi = @($devices | Where-Object { ($_.hardware_ids -join ' ') -match 'CLV0001' }).Count -gt 0
$verdict = @()
foreach ($h in $hits)  { $verdict += "[high] $($h.known_as) ($($h.id))" }
foreach ($l in $lamps) { $verdict += "[high] HID LampArray device $($l.id)" }
if ($clevoMethod) { $verdict += '[medium] Clevo WMI method class present: keyboard probably controlled by firmware through WMI' }
if (-not $verdict.Count) { $verdict += '[none] no known lighting controller identified' }

$report = [ordered]@{
  probe_version = 1; os = $(if ($os) { "$($os.Caption) $($os.Version)" }); administrator = $isAdmin
  dmi = [ordered]@{ sys_vendor = $cs.Manufacturer; product_name = $cs.Model; product_family = $cs.SystemFamily
    product_sku = $cs.SystemSKUNumber; board_vendor = $bb.Manufacturer; board_name = $bb.Product
    bios_version = $bios.SMBIOSBIOSVersion }
  cpu = $cpu.Name; devices = $devices; clevo_wmi = $clevoClasses; vendor_wmi = $vendorClasses
  firmware_query = $firmware; verdict = $verdict
}
$report | ConvertTo-Json -Depth 8 | Set-Content -Path $Output -Encoding UTF8

'Lumora hardware probe (read-only)'
''
"Machine : $($cs.Manufacturer) $($cs.Model) (board $($bb.Product), BIOS $($bios.SMBIOSBIOSVersion))"
"CPU     : $($cpu.Name)"
'Lighting controllers:'
$verdict | ForEach-Object { "  $_" }
if ($clevoMethod -and -not $QueryFirmware) {
  'Zones   : not known yet. Run again as administrator with -QueryFirmware to ask the firmware.'
}
if (-not $classes.Count) { 'Note    : root\WMI could not be read; run as administrator for a complete report.' }
"Full report: $((Resolve-Path $Output).Path) (no serial numbers included)"
