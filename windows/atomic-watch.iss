[Setup]
AppId={{D9F8F3C1-1F4B-4D65-9F0C-0A70C0210001}}
AppName=Atomic Watch
AppVersion=0.2.1
AppPublisher=Atomic Watch
DefaultDirName={autopf}\Atomic Watch
DefaultGroupName=Atomic Watch
OutputDir=..\dist
OutputBaseFilename=AtomicWatch-Setup-0.2.1-x64
ArchitecturesInstallIn64BitMode=x64
ArchitecturesAllowed=x64
Compression=lzma
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\atomic-watch.exe

[Files]
Source: "..\target\x86_64-pc-windows-msvc\release\atomic-watch.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Atomic Watch"; Filename: "{app}\atomic-watch.exe"
Name: "{autodesktop}\Atomic Watch"; Filename: "{app}\atomic-watch.exe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional icons:"; Flags: unchecked

[Run]
Filename: "{app}\atomic-watch.exe"; Description: "Launch Atomic Watch"; Flags: postinstall nowait skipifsilent
