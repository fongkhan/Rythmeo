# Installe le setup dans un dossier d'essai, vérifie, met à jour, désinstalle, et contrôle qu'il ne reste rien.
# Refuse de tourner si Rythmeo est déjà installé, pour ne pas toucher à une vraie installation.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$setup = Get-ChildItem (Join-Path $root 'dist') -Filter 'Rythmeo-Setup-*.exe' | Sort-Object LastWriteTime | Select-Object -Last 1
if (-not $setup) { throw 'Aucun setup dans dist.' }
$dir = Join-Path ([IO.Path]::GetTempPath()) 'Essai de Rythmeo'
$uninstall = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'

function Installed { @(Get-ChildItem $uninstall -ErrorAction SilentlyContinue | Where-Object { $_.GetValue('DisplayName') -eq 'Rythmeo' }).Count }
function State {
  foreach ($k in 'Classes\.detx', 'Classes\Rythmeo.DetX', 'Rythmeo') { "$k=$(Test-Path "HKCU:\Software\$k")" }
  "defaut=$((Get-ItemProperty 'HKCU:\Software\Classes\.detx' -ErrorAction SilentlyContinue).'(default)')"
  "applis=$((Get-ItemProperty 'HKCU:\Software\RegisteredApplications' -ErrorAction SilentlyContinue).Rythmeo)"
  "menu=$(@(Get-ChildItem "$env:APPDATA\Microsoft\Windows\Start Menu\Programs" -Recurse -Filter 'Rythmeo.lnk' -ErrorAction SilentlyContinue).Count)"
}
function Check([bool]$ok, [string]$what) { if (-not $ok) { throw "Échec : $what" }; "ok  $what" }
function Run([string]$exe, [string[]]$extra) {
  $p = Start-Process $exe -ArgumentList (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') + $extra) -PassThru -Wait
  if ($p.ExitCode -ne 0) { throw "$exe : code $($p.ExitCode)" }
}

if ((Installed) -gt 0 -or (Test-Path $dir)) { throw 'Rythmeo est déjà installé ici : essai refusé.' }
$before = @(State)
$install = @('/CURRENTUSER', '/LANG=fr', "/DIR=`"$dir`"")
Run $setup.FullName $install
Check (Test-Path "$dir\rythmeo.exe") 'application installée'
Check ((Installed) -eq 1) 'une entrée de désinstallation'
$command = (Get-ItemProperty 'HKCU:\Software\Classes\Rythmeo.DetX\shell\open\command').'(default)'
Check ($command -eq "`"$dir\rythmeo.exe`" `"%1`"") 'association .detx'
foreach ($f in 'LICENSE.txt', 'THIRD-PARTY.txt', 'ffmpeg\LICENSE-FFmpeg.txt') { Check (Test-Path "$dir\$f") $f }
foreach ($t in 'ffmpeg', 'ffprobe') {
  & "$dir\ffmpeg\$t.exe" -hide_banner -version | Out-Null
  Check ($LASTEXITCODE -eq 0) "$t se lance"
}
Run $setup.FullName $install
Check ((Installed) -eq 1) 'mise à jour par-dessus'
# Comme depuis Rythmeo : l'installateur silencieux rouvre l'application, et seulement si on le lui demande.
$log = Join-Path ([IO.Path]::GetTempPath()) 'essai-rythmeo.log'
foreach ($ask in $false, $true) {
  Remove-Item $log -Force -Confirm:$false -ErrorAction SilentlyContinue
  $extra = $install + "/LOG=`"$log`""
  if ($ask) { $extra += '/RELANCER=1' }
  Run $setup.FullName $extra
  $runs = @(Select-String -Path $log -CaseSensitive -SimpleMatch '-- Run entry --').Count
  Check ($runs -eq $(if ($ask) { 2 } else { 1 })) "relance : $ask ($runs programmes lancés)"
}
Start-Sleep -Seconds 2
Get-Process rythmeo -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq "$dir\rythmeo.exe" } | Stop-Process -Force -Confirm:$false
Remove-Item $log -Force -Confirm:$false -ErrorAction SilentlyContinue
Run "$dir\unins000.exe" @()
# Le désinstalleur se relance depuis un dossier temporaire : on attend qu'il ait fini.
for ($i = 0; $i -lt 60 -and ((Test-Path $dir) -or (Installed) -gt 0); $i++) { Start-Sleep -Milliseconds 500 }
Check (-not (Test-Path $dir)) 'dossier supprimé'
$diff = Compare-Object $before @(State)
Check (-not $diff) "registre et menu comme avant $($diff | Out-String)"
