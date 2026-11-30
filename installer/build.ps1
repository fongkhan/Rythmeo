# Construit l'installateur dans dist\. Nécessite Rust, Inno Setup 6 et un accès à GitHub (FFmpeg, une seule fois).
param([string]$Iscc = '')
$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$root = Split-Path $PSScriptRoot
$cache = Join-Path $root 'target\installer'
New-Item -ItemType Directory -Force $cache | Out-Null

if (-not $Iscc) {
  $Iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") |
    Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $Iscc) { throw 'Inno Setup 6 est introuvable : winget install JRSoftware.InnoSetup' }

# FFmpeg LGPL, vérifié avec la somme publiée par l'éditeur.
$name = 'ffmpeg-n8.1-latest-win64-lgpl-shared-8.1'
$zip = Join-Path $cache "$name.zip"
$sums = Join-Path $cache 'checksums.sha256'
if (-not (Test-Path $zip) -or -not (Test-Path $sums)) {
  $base = 'https://github.com/BtbN/FFmpeg-Builds/releases/download/latest'
  $ProgressPreference = 'SilentlyContinue'
  Invoke-WebRequest "$base/checksums.sha256" -OutFile $sums -UseBasicParsing
  Invoke-WebRequest "$base/$name.zip" -OutFile $zip -UseBasicParsing
}
$line = Get-Content $sums | Where-Object { $_ -match "\s\*?$([regex]::Escape("$name.zip"))$" } | Select-Object -First 1
if (-not $line) { throw "Somme de contrôle absente pour $name.zip" }
$expected = ($line -split '\s+')[0]
if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $expected) {
  Remove-Item $zip, $sums -Confirm:$false
  throw 'FFmpeg corrompu : relancez la commande pour le télécharger à nouveau.'
}
$ff = Join-Path $cache $name
if (-not (Test-Path "$ff\bin\ffmpeg.exe")) { Expand-Archive $zip -DestinationPath $cache -Force }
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
  cargo build --release -p rythmeo-app
  if ($LASTEXITCODE -ne 0) { throw 'La compilation a échoué.' }
} finally { Pop-Location }
$app = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$icon = Get-ChildItem (Join-Path $root 'target\release\build') -Recurse -Filter rythmeo.ico | Sort-Object LastWriteTime | Select-Object -Last 1
if (-not $icon) { throw 'Icône introuvable dans target\release\build.' }

& $Iscc /Qp "/DAppVersion=$app" "/DFFmpegDir=$ff" "/DNoticeFile=$notice" "/DIconFile=$($icon.FullName)" (Join-Path $PSScriptRoot 'rythmeo.iss')
if ($LASTEXITCODE -ne 0) { throw 'La construction de l''installateur a échoué.' }
$out = Join-Path $root "dist\Rythmeo-Setup-$app.exe"
'{0}  ({1:N0} Mo)' -f $out, ((Get-Item $out).Length / 1MB)
(Get-FileHash $out -Algorithm SHA256).Hash
