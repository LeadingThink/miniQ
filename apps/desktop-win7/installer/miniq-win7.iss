; Inno Setup 6 configuration for miniQ Legacy on Windows 7 SP1.
; Build after producing the two executables in the same staging directory.
#define AppName "miniQ Legacy"
#define AppVersion "0.1.259"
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
; Never let Restart Manager close unrelated lockers or restart applications.
CloseApplications=no
RestartApplications=no

[Files]
Source: "..\release\{#AppExeName}"; DestName: "miniq-install-helper.exe"; Flags: dontcopy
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

[Code]
function HasSwitch(const Name: String): Boolean;
var
	I, Separator: Integer;
	Argument: String;
begin
	Result := False;
	for I := 1 to ParamCount do
	begin
		Argument := ParamStr(I);
		{ Reject dangerous names even with =value; do not use prefix matching. }
		Separator := Pos('=', Argument);
		if Separator > 0 then Argument := Copy(Argument, 1, Separator - 1);
		if CompareText(Argument, Name) = 0 then Result := True;
	end;
end;

function InitializeSetup(): Boolean;
var
	Error: String;
begin
	Result := False;
	{ Inno 6.4.3 also reads process-management flags from /LOADINF files. }
	if HasSwitch('/CLOSEAPPLICATIONS') or HasSwitch('/FORCECLOSEAPPLICATIONS') or
		HasSwitch('/RESTARTAPPLICATIONS') or HasSwitch('/LOADINF') then
	begin
		Error := '安装已停止：不允许 /CLOSEAPPLICATIONS、/FORCECLOSEAPPLICATIONS、/RESTARTAPPLICATIONS 或 /LOADINF（包括带 = 的形式）。这些参数可能绕过安装目录校验与强退确认并关闭或重启其他程序。请移除这些参数后重试；允许使用 /NOCLOSEAPPLICATIONS 仅检查占用。';
		Log(Error);
		SuppressibleMsgBox(Error, mbCriticalError, MB_OK, IDOK);
		Exit;
	end;
	Result := True;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
	Helper, Arguments: String;
	Code: Integer;
begin
	Result := '';
	ExtractTemporaryFile('miniq-install-helper.exe');
	Helper := ExpandConstant('{tmp}\miniq-install-helper.exe');
	Arguments := '--prepare-install ' + AddQuotes(ExpandConstant('{app}'));
	{ Explicit opt-out still checks locks but never sends messages, RPC or force. }
	if HasSwitch('/NOCLOSEAPPLICATIONS') then Arguments := Arguments + ' --check-only';
	if not Exec(Helper, Arguments, '', SW_HIDE, ewWaitUntilTerminated, Code) then
	begin
		Result := '无法启动安装前退出助手，安装已停止。';
		Exit;
	end;
	if Code = 20 then
	begin
		{ Silent installation never authorizes force, including /SUPPRESSMSGBOXES. }
		if WizardSilent then
		begin
			Result := '旧版 miniQ Legacy 未正常退出。静默安装不会强退，请手动退出后重试。';
			Exit;
		end;
		if MsgBox('当前安装目录中的 miniQ Legacy 或后台未正常退出。强制结束可能丢失未发送草稿并中断正在执行的任务。只结束此安装目录内已核验的程序；不会关闭其他目录、现代 miniQ、djQ 或其他占用者。是否确认强制结束？', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) <> IDYES then
		begin
			Result := '已取消强制退出，安装已停止。请从托盘退出旧程序后重试。';
			Exit;
		end;
		if not Exec(Helper, Arguments + ' --force-confirmed', '', SW_HIDE, ewWaitUntilTerminated, Code) then
		begin
			Result := '无法启动已确认的退出助手，安装已停止。';
			Exit;
		end;
	end;
	if Code <> 0 then
		Result := '无法安全退出当前安装目录的程序，或文件仍被占用/权限不足。安装已停止，请手动退出占用程序后重试。';
end;