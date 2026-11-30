# Fournit le FFmpeg LGPL livré avec Rythmeo, vérifié avec la somme publiée par l'éditeur. Renvoie son dossier.
$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$cache = Join-Path (Split-Path $PSScriptRoot) 'target\installer'
New-Item -ItemType Directory -Force $cache | Out-Null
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
if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne ($line -split '\s+')[0]) {
  Remove-Item $zip, $sums -Confirm:$false
  throw 'FFmpeg corrompu : relancez la commande pour le télécharger à nouveau.'
}
$ff = Join-Path $cache $name
if (-not (Test-Path "$ff\bin\ffmpeg.exe")) { Expand-Archive $zip -DestinationPath $cache -Force }
$ff
