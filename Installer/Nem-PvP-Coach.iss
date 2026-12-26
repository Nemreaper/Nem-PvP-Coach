#ifndef AppVersion
  #error "AppVersion must be passed via /DAppVersion=X.Y.Z (no leading v)"
#endif
#ifndef AppVerNumeric
  #error "AppVerNumeric must be passed via /DAppVerNumeric=X.Y.Z.0"
#endif
#ifndef SourceDir
  #error "SourceDir must be passed via /DSourceDir=<absolute path>"
#endif
#ifndef OutputDir
  #error "OutputDir must be passed via /DOutputDir=<absolute path>"
#endif

[Setup]
AppId={{BE21FC7E-BF35-4098-8459-DF70F8932F62}
AppName=Nem PvP Coach
AppVersion={#AppVersion}
AppVerName=Nem PvP Coach v{#AppVersion}
AppPublisher=Nemreaper
AppPublisherURL=https://github.com/Nemreaper/Nem-PvP-Coach
AppSupportURL=https://github.com/Nemreaper/Nem-PvP-Coach/issues
AppUpdatesURL=https://github.com/Nemreaper/Nem-PvP-Coach/releases
DefaultDirName={localappdata}\Programs\Nem PvP Coach
DefaultGroupName=Nem PvP Coach
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes
CloseApplicationsFilter=*.exe
RestartApplications=no
UninstallDisplayName=Nem PvP Coach
UninstallDisplayIcon={app}\NemPvPCoach.exe
SetupIconFile=..\assets\AppIcon.ico
VersionInfoCompany=Nemreaper
VersionInfoProductName=Nem PvP Coach
VersionInfoVersion={#AppVerNumeric}
OutputDir={#OutputDir}
OutputBaseFilename=Nem-PvP-Coach-v{#AppVersion}-windows-x64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesEnvironment=no

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\NemPvPCoach.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Nem PvP Coach"; Filename: "{app}\NemPvPCoach.exe"
Name: "{autodesktop}\Nem PvP Coach"; Filename: "{app}\NemPvPCoach.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\NemPvPCoach.exe"; Description: "{cm:LaunchProgram,{#StringChange('Nem PvP Coach', '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\NemPvPCoach.exe.old"
Type: files; Name: "{app}\NemPvPCoach.exe.old.*"
Type: files; Name: "{app}\NemPvPCoach.exe.new.*"
Type: files; Name: "{app}\.nem-update-write-probe.*"
Type: dirifempty; Name: "{app}"

[Code]
function IsFileLocked(const FileName: string): Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if not FileExists(FileName) then
    Exit;
  try
    Stream := TFileStream.Create(FileName, fmOpenReadWrite or fmShareExclusive);
    try
    finally
      Stream.Free;
    end;
  except
    Result := True;
  end;
end;

function AnyAppBinaryLocked(): Boolean;
begin
  Result := IsFileLocked(ExpandConstant('{app}\NemPvPCoach.exe'));
end;

function InitializeUninstall(): Boolean;
begin
  Result := True;
  while AnyAppBinaryLocked() do
  begin
    if UninstallSilent then
    begin
      Result := False;
      Exit;
    end;
    if MsgBox('Nem PvP Coach is currently running. Please close it, then click Retry to uninstall.', mbError, MB_RETRYCANCEL) <> IDRETRY then
    begin
      Result := False;
      Exit;
    end;
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: string;
begin
  if (CurUninstallStep = usPostUninstall) and (not UninstallSilent) then
  begin
    DataDir := ExpandConstant('{localappdata}\NemPvPCoach');
    if DirExists(DataDir) then
    begin
      if MsgBox('Also remove saved settings and local data in:' + #13#10 + DataDir + #13#10#13#10 + 'Choose No to keep your data if you plan to reinstall or use the portable ZIP.', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(DataDir, True, True, True);
    end;
  end;
end;
