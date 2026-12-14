# Construit l'installateur dans dist\. Nécessite Rust, Inno Setup 6 et un accès à GitHub (FFmpeg, une seule fois).
# -Essai construit Rythmeo-Setup-<version>-essai.exe, sans toucher au setup publié.
param([string]$Iscc = '', [switch]$Essai)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$cache = Join-Path $root 'target\installer'
New-Item -ItemType Directory -Force $cache | Out-Null

if (-not $Iscc) {
  $Iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") |
    Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $Iscc) { throw 'Inno Setup 6 est introuvable : winget install JRSoftware.InnoSetup' }

$ff = & (Join-Path $PSScriptRoot 'ffmpeg.ps1')
$version = (& "$ff\bin\ffmpeg.exe" -hide_banner -version | Select-Object -First 1)
$notice = Join-Path $cache 'LISEZ-MOI-FFmpeg.txt'
@"
Rythmeo utilise FFmpeg (https://ffmpeg.org), distribué sous licence LGPL : voir LICENSE-FFmpeg.txt.
FFmpeg est un programme séparé, non modifié ; vous pouvez remplacer les fichiers de ce dossier par une autre version.

$version
Binaires : https://github.com/BtbN/FFmpeg-Builds (variante win64-lgpl-shared)
Code source : https://github.com/FFmpeg/FFmpeg, révision indiquée ci-dessus après « -g »
Recettes de construction et bibliothèques liées : https://github.com/BtbN/FFmpeg-Builds
"@ | Out-File $notice -Encoding utf8

Push-Location $root
try {
  cargo build --locked --release -p rythmeo-app
  if ($LASTEXITCODE -ne 0) { throw 'La compilation a échoué.' }
} finally { Pop-Location }
$app = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$icon = Get-ChildItem (Join-Path $root 'target\release\build') -Recurse -Filter rythmeo.ico | Sort-Object LastWriteTime | Select-Object -Last 1
if (-not $icon) { throw 'Icône introuvable dans target\release\build.' }

$name = "Rythmeo-Setup-$app" + $(if ($Essai) { '-essai' })
& $Iscc /Qp "/F$name" "/DAppVersion=$app" "/DFFmpegDir=$ff" "/DNoticeFile=$notice" "/DIconFile=$($icon.FullName)" (Join-Path $PSScriptRoot 'rythmeo.iss')
if ($LASTEXITCODE -ne 0) { throw 'La construction de l''installateur a échoué.' }
$out = Join-Path $root "dist\$name.exe"
'{0}  ({1:N0} Mo)' -f $out, ((Get-Item $out).Length / 1MB)
(Get-FileHash $out -Algorithm SHA256).Hash
