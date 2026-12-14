; MediaHub Windows x64 Installer Script (Inno Setup 6)
; Compile with: "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" installer\mediahub.iss

#ifndef MyAppVersion
  #define MyAppVersion "0.6.0-beta.1"
#endif

[Setup]
AppName=MediaHub
AppVersion={#MyAppVersion}
AppPublisher=MediaHub
AppPublisherURL=https://marwanmohsenahmed.github.io/media-hub/
DefaultDirName={localappdata}\Programs\MediaHub
DefaultGroupName=MediaHub
UninstallDisplayIcon={app}\media-hub.exe
SetupIconFile=..\crates\app-ui\assets\mediahub.ico
OutputDir=..\target\release-pkg
OutputBaseFilename=MediaHub-Setup-v{#MyAppVersion}-windows-x64
Compression=lzma2/ultra64
SolidCompression=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Tasks]
Name: "desktopicon"; Description: "Create a &Desktop shortcut"; GroupDescription: "Additional shortcuts:"

[Files]
Source: "..\target\release\media-hub.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\MediaHub"; Filename: "{app}\media-hub.exe"
Name: "{group}\Uninstall MediaHub"; Filename: "{uninstallexe}"
Name: "{autodesktop}\MediaHub"; Filename: "{app}\media-hub.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\media-hub.exe"; Description: "Launch MediaHub"; Flags: nowait postinstall skipifsilent
