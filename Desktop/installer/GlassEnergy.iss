#define AppVersion "4.0.0"
[Setup]
AppId={{A49835EB-7C54-4C5C-9DD9-E80D22323447}
AppName=Glass Energy
AppVersion={#AppVersion}
AppPublisher=Glass Energy
DefaultDirName={localappdata}\Programs\Glass Energy
DefaultGroupName=Glass Energy
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
AppMutex=GlassEnergy.Desktop
CloseApplications=yes
RestartApplications=no
UninstallDisplayIcon={app}\GlassEnergy.exe
SetupIconFile=..\app\GlassEnergy.ico
LicenseFile=..\app\LICENSE.txt
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
OutputDir=..\output
OutputBaseFilename=GlassEnergy-Setup-{#AppVersion}
VersionInfoVersion=4.0.0.0
VersionInfoDescription=Glass Energy Setup
[Languages]
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"
[Tasks]
Name: "desktopicon"; Description: "Создать ярлык на рабочем столе"; GroupDescription: "Ярлыки:"
[Files]
Source: "..\app\target\release\glass-energy.exe"; DestDir: "{app}"; DestName: "GlassEnergy.exe"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\app\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\app\MPL-2.0.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\app\THIRD_PARTY_NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\app\assets\Inter-OFL.txt"; DestDir: "{app}"; Flags: ignoreversion
[Icons]
Name: "{group}\Glass Energy"; Filename: "{app}\GlassEnergy.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\Glass Energy"; Filename: "{app}\GlassEnergy.exe"; WorkingDir: "{app}"; Tasks: desktopicon
[Run]
Filename: "{app}\GlassEnergy.exe"; Description: "Запустить Glass Energy"; Flags: nowait postinstall skipifsilent
