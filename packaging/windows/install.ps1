<# Installs Lumora for the current user. No administrator rights needed.
   powershell -ExecutionPolicy Bypass -File install.ps1 [-Remove] #>
param([string]$From = "$PSScriptRoot\..\..\target\release", [switch]$Remove)
$ErrorActionPreference = 'Stop'
$dir = "$env:LOCALAPPDATA\Programs\Lumora"
$link = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Lumora.lnk"
if (Test-Path "$dir\lumora.exe") {
  & "$dir\lumora.exe" quit 2>$null
  Start-Sleep 1
}
if ($Remove) {
  if (Test-Path "$dir\lumora.exe") { & "$dir\lumora.exe" autostart off 2>$null }
  foreach ($f in "$dir\lumora.exe", "$dir\lumorad.exe", "$dir\lumora-gui.exe", $link) {
    if (Test-Path $f) { Remove-Item $f }
  }
  "Removed. Your settings are still in $env:APPDATA\lumora."
  return
}
New-Item -ItemType Directory -Force $dir | Out-Null
foreach ($b in 'lumora.exe', 'lumorad.exe', 'lumora-gui.exe') { Copy-Item "$From\$b" $dir -Force }
$s = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
$s.TargetPath = "$dir\lumora-gui.exe"
$s.Save()
& "$dir\lumora.exe" autostart on
& "$dir\lumora.exe" start
"Installed in $dir. Lumora is in the Start menu and the tray."
