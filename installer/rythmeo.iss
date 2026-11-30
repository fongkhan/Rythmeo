; Installateur de Rythmeo. Construit par installer\build.ps1, qui fournit AppVersion et FFmpegDir.
#ifndef AppVersion
  #error Lancez installer\build.ps1
#endif

#define AppName "Rythmeo"
#define Url "https://github.com/fongkhan/Rythmeo"

[Setup]
; Identifiant propre : ne touche jamais à l'ancien Cappella de Chinkel.
AppId={{3E9C1D52-8A46-4F0B-A7D3-51B7E2C6F094}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=Projet Rythmeo
AppCopyright=Logiciel libre, GNU GPL version 3
VersionInfoCompany=Projet Rythmeo
VersionInfoCopyright=Logiciel libre, GNU GPL version 3
AppPublisherURL={#Url}
AppSupportURL={#Url}/issues
DefaultDirName={autopf}\Rythmeo
DefaultGroupName=Rythmeo
DisableProgramGroupPage=yes
; Sans droits administrateur par défaut ; l'utilisateur peut choisir « pour tous ».
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\dist
OutputBaseFilename=Rythmeo-Setup-{#AppVersion}
SetupIconFile={#IconFile}
UninstallDisplayIcon={app}\rythmeo.exe
UninstallDisplayName={#AppName}
Compression=lzma2/ultra64
SolidCompression=yes
LZMANumBlockThreads=4
WizardStyle=modern
CloseApplications=yes
ChangesAssociations=yes
VersionInfoVersion={#AppVersion}

[Languages]
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
fr.Associate=Associer les fichiers .detx à Rythmeo
en.Associate=Associate .detx files with Rythmeo

[Tasks]
Name: "associate"; Description: "{cm:Associate}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "..\target\release\rythmeo.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\THIRD-PARTY.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\CHANGELOG.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#FFmpegDir}\bin\ffmpeg.exe"; DestDir: "{app}\ffmpeg"; Flags: ignoreversion
Source: "{#FFmpegDir}\bin\ffprobe.exe"; DestDir: "{app}\ffmpeg"; Flags: ignoreversion
Source: "{#FFmpegDir}\bin\*.dll"; DestDir: "{app}\ffmpeg"; Flags: ignoreversion
Source: "{#FFmpegDir}\LICENSE.txt"; DestDir: "{app}\ffmpeg"; DestName: "LICENSE-FFmpeg.txt"; Flags: ignoreversion
Source: "{#NoticeFile}"; DestDir: "{app}\ffmpeg"; Flags: ignoreversion

[InstallDelete]
; Une mise à jour ne laisse pas d'anciennes bibliothèques FFmpeg.
Type: files; Name: "{app}\ffmpeg\*.dll"

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\rythmeo.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\rythmeo.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\rythmeo.exe"; Parameters: "--associer"; Tasks: associate; Flags: runasoriginaluser
Filename: "{app}\rythmeo.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
; Mise à jour lancée depuis Rythmeo : il se rouvre, sans droits particuliers.
Filename: "{app}\rythmeo.exe"; Check: Relaunch; Flags: nowait runasoriginaluser skipifnotsilent

[UninstallRun]
; Ne retire l'association que si elle désigne cet exécutable.
Filename: "{app}\rythmeo.exe"; Parameters: "--dissocier"; RunOnceId: "dissocier"

[UninstallDelete]
; Les copies de travail se refont ; les préférences et sauvegardes automatiques restent.
Type: filesandordirs; Name: "{localappdata}\Rythmeo\Videos"
Type: dirifempty; Name: "{localappdata}\Rythmeo"

[Code]
function Relaunch: Boolean;
begin
  Result := ExpandConstant('{param:RELANCER|0}') = '1';
end;
