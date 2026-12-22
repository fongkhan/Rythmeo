# Construit le paquet MSIX destiné au Microsoft Store (le Store le signe lui-même), dans dist\.
# Nécessite le SDK Windows. L'identité (publique : tout paquet du Store la contient) vient de Partner Center > Identité du produit ;
# un programme dérivé doit indiquer la sienne.
param(
  [string]$Name = 'fongkhan.Rythmeo',
  [string]$Publisher = 'CN=0CE299CD-C591-4FEB-9CA0-1D0EA0A852EE',
  [string]$PublisherName = 'fongkhan'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$makeappx = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" -ErrorAction SilentlyContinue | Sort-Object FullName | Select-Object -Last 1
if (-not $makeappx) { throw 'makeappx.exe est introuvable : installez le SDK Windows.' }
$ff = & (Join-Path $PSScriptRoot 'ffmpeg.ps1')
$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
# Le Store refuse un premier nombre nul et réserve le quatrième : 0.6.0 y devient 1.6.0.0.
$n = $version.Split('.')
$packageVersion = '{0}.{1}.{2}.0' -f ([int]$n[0] + 1), $n[1], $n[2]

Push-Location $root
try {
  cargo build --locked --release -p rythmeo-app
  if ($LASTEXITCODE -ne 0) { throw 'La compilation a échoué.' }
  $stage = Join-Path $root 'target\msix'
  if (Test-Path $stage) { Remove-Item $stage -Recurse -Force -Confirm:$false }
  New-Item -ItemType Directory -Force "$stage\ffmpeg", "$stage\Assets" | Out-Null
  cargo run -q --locked --release -p rythmeo-app --example icon -- "$stage\Assets" msix
  if ($LASTEXITCODE -ne 0) { throw 'Les icônes n''ont pas pu être écrites.' }
} finally { Pop-Location }

Copy-Item "$root\target\release\rythmeo.exe" $stage
Copy-Item "$root\LICENSE" "$stage\LICENSE.txt"
Copy-Item "$root\THIRD-PARTY.txt", "$root\README.md", "$root\CHANGELOG.md" $stage
Copy-Item "$ff\bin\ffmpeg.exe", "$ff\bin\ffprobe.exe", "$ff\bin\*.dll" "$stage\ffmpeg"
Copy-Item "$ff\LICENSE.txt" "$stage\ffmpeg\LICENSE-FFmpeg.txt"
$notice = Join-Path $root 'target\installer\LISEZ-MOI-FFmpeg.txt'
if (-not (Test-Path $notice)) { throw 'Lancez d''abord installer\build.ps1, qui écrit la notice de FFmpeg.' }
Copy-Item $notice "$stage\ffmpeg"

$esc = { param($s) [Security.SecurityElement]::Escape($s) }
$manifest = @"
<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
         xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
         xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
         IgnorableNamespaces="uap rescap">
  <Identity Name="$(& $esc $Name)" Publisher="$(& $esc $Publisher)" Version="$packageVersion" ProcessorArchitecture="x64" />
  <Properties>
    <DisplayName>Rythmeo</DisplayName>
    <PublisherDisplayName>$(& $esc $PublisherName)</PublisherDisplayName>
    <Logo>Assets\StoreLogo.png</Logo>
  </Properties>
  <Dependencies>
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.26100.0" />
  </Dependencies>
  <Resources>
    <Resource Language="fr-FR" />
  </Resources>
  <Applications>
    <Application Id="Rythmeo" Executable="rythmeo.exe" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements DisplayName="Rythmeo" Description="Détection et bande rythmo pour le doublage" BackgroundColor="transparent"
                          Square150x150Logo="Assets\Square150x150Logo.png" Square44x44Logo="Assets\Square44x44Logo.png">
        <uap:DefaultTile Wide310x150Logo="Assets\Wide310x150Logo.png" />
      </uap:VisualElements>
      <Extensions>
        <uap:Extension Category="windows.fileTypeAssociation">
          <uap:FileTypeAssociation Name="detx">
            <uap:DisplayName>Bande rythmo DetX</uap:DisplayName>
            <uap:Logo>Assets\DetxLogo.png</uap:Logo>
            <uap:SupportedFileTypes>
              <uap:FileType>.detx</uap:FileType>
              <uap:FileType>.det</uap:FileType>
            </uap:SupportedFileTypes>
          </uap:FileTypeAssociation>
        </uap:Extension>
      </Extensions>
    </Application>
  </Applications>
  <Capabilities>
    <rescap:Capability Name="runFullTrust" />
  </Capabilities>
</Package>
"@
[IO.File]::WriteAllText("$stage\AppxManifest.xml", $manifest, (New-Object Text.UTF8Encoding $false))
New-Item -ItemType Directory -Force (Join-Path $root 'dist') | Out-Null
$out = Join-Path $root "dist\Rythmeo-$version.msix"
& $makeappx.FullName pack /o /d $stage /p $out | Select-Object -Last 2
if ($LASTEXITCODE -ne 0) { throw 'Le paquet n''a pas pu être construit.' }
'{0}  ({1:N0} Mo)' -f $out, ((Get-Item $out).Length / 1MB)
