; Run from the repository root: iscc /DVersion=0.1.0 packaging\windows\volna.iss
#ifndef Version
  #error Pass the version: /DVersion=x.y.z
#endif

[Setup]
AppId={{6B0E5B0E-3B7B-4D0B-9C43-5E1B7A0F2C61}
AppName=Volna
AppVersion={#Version}
AppPublisher=sharapajura-beep
AppPublisherURL=https://github.com/sharapajura-beep/Volna
SourceDir=..\..
OutputDir=dist
OutputBaseFilename=Volna-Windows-Setup
SetupIconFile=packaging\windows\volna.ico
UninstallDisplayIcon={app}\volna.exe
DefaultDirName={autopf}\Volna
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
WizardStyle=modern
Compression=lzma2
SolidCompression=yes

[Languages]
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "uk"; MessagesFile: "compiler:Languages\Ukrainian.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "target\release\volna.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Volna"; Filename: "{app}\volna.exe"
Name: "{autodesktop}\Volna"; Filename: "{app}\volna.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\volna.exe"; Description: "{cm:LaunchProgram,Volna}"; Flags: nowait postinstall skipifsilent
