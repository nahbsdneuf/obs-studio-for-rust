; Inno Setup script for the Windows installer.
; It installs obs.exe with ffmpeg.exe and ffprobe.exe next to it, plus
; Start Menu and desktop shortcuts and an uninstaller.
;
; Build from the repo root with Inno Setup 6:
;   ISCC.exe installer\obs-setup.iss
; Optional defines: /DAppVersion=0.2.1

#define AppName "OBS Studio (Rust remake)"
#define AppExe "obs.exe"
#define AppPublisher "nahbsdneuf"
#define AppURL "https://github.com/nahbsdneuf/obs-studio-for-rust"
#define StageDir "..\dist\installer"

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

[Setup]
AppId={{8E2B7C4A-5D3F-4A91-B6C2-1F0D9A7E3B55}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}
AppUpdatesURL={#AppURL}
VersionInfoVersion={#AppVersion}
DefaultDirName={autopf}\OBS Rust
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=obs-setup-windows-x86_64
SetupIconFile=assets\obs.ico
UninstallDisplayIcon={app}\{#AppExe}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: checkedonce

[Files]
Source: "{#StageDir}\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\ffmpeg.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\ffprobe.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "assets\obs.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; IconFilename: "{app}\obs.ico"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; IconFilename: "{app}\obs.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "Launch {#AppName}"; Flags: nowait postinstall skipifsilent
