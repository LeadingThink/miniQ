; Inno Setup 6 configuration for miniQ Legacy on Windows 7 SP1.
; Build after producing the two executables in the same staging directory.
#define AppName "miniQ Legacy"
#define AppVersion "0.1.257"
#define AppPublisher "LeadingThink"
#define AppExeName "miniq-desktop-win7.exe"

[Setup]
AppId={{C7F5F1EA-7B7B-4A3A-9D4A-8E0C8B2F7A71}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={autopf}\miniQ Legacy
DefaultGroupName=miniQ Legacy
OutputDir=..\dist
OutputBaseFilename=miniq-legacy-win7-setup
Compression=lzma
SolidCompression=yes
PrivilegesRequired=lowest
MinVersion=6.1sp1
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\{#AppExeName}

[Files]
Source: "..\release\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\release\miniq-daemon.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\miniQ Legacy"; Filename: "{app}\{#AppExeName}"; Parameters: "start"
Name: "{autodesktop}\miniQ Legacy"; Filename: "{app}\{#AppExeName}"; Parameters: "start"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; GroupDescription: "附加图标："

[Run]
Filename: "{app}\{#AppExeName}"; Parameters: "--check-runtime"; Description: "检查 miniQ Legacy 运行环境"; Flags: postinstall skipifsilent
Filename: "{sys}\notepad.exe"; Parameters: """{app}\README.md"""; Description: "查看 miniQ Legacy 使用说明"; Flags: postinstall skipifsilent unchecked

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\miniq-win7\logs"