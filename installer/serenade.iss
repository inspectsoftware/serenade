; `cargo xtask package` builds this. It passes Version, Files and Output, and Rehearsal for a build
; that installs beside a real copy without touching it.

#ifndef Version
  #error Build this with: cargo xtask package
#endif

#ifdef Rehearsal
  #define Name "Serenade Rehearsal"
  #define Identity "Serenade.Rehearsal"
#else
  #define Name "Serenade"
  #define Identity "Serenade.Player"
#endif
#define Program "serenade.exe"
#define Helper "serenade-web.exe"
#define Page "https://github.com/inspectsoftware/serenade"

[Setup]
AppId={#Identity}
AppName={#Name}
AppVersion={#Version}
AppVerName={#Name} {#Version}
AppPublisher=inspectsoftware
AppPublisherURL={#Page}
AppSupportURL={#Page}/issues
AppUpdatesURL={#Page}/releases
VersionInfoVersion={#Version}
VersionInfoDescription={#Name} installer
DefaultDirName={userpf}\{#Name}
DisableDirPage=auto
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
SetupArchitecture=x64
MinVersion=10.0.18362
CloseApplications=no
SourceDir={#Files}
OutputDir={#Output}
OutputBaseFilename=Serenade-{#Version}-setup
SetupIconFile=serenade.ico
UninstallDisplayName={#Name}
UninstallDisplayIcon={app}\{#Program}
WizardStyle=modern dynamic
WizardImageFile=wizard.png
WizardSmallImageFile=wizard-small.png
WizardImageFileDynamicDark=wizard.png
WizardSmallImageFileDynamicDark=wizard-small.png
Compression=lzma2/ultra64
SolidCompression=yes

[Tasks]
Name: desktop; Description: "Put a shortcut on the desktop"; Flags: unchecked

[Files]
Source: "{#Program}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Helper}"; DestDir: "{app}"; Flags: ignoreversion
Source: "LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "licences.html"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\{#Name}"; Filename: "{app}\{#Program}"; AppUserModelID: "{#Identity}"
Name: "{userdesktop}\{#Name}"; Filename: "{app}\{#Program}"; AppUserModelID: "{#Identity}"; Tasks: desktop

[Run]
Filename: "{app}\{#Program}"; Description: "Start {#Name}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\{#Program}"; Parameters: "{param:START|}"; Flags: nowait; Check: IsUpdate

[Code]
const
  StartEntries = 'Software\Microsoft\Windows\CurrentVersion\Run';
  StartSwitches = 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run';
  StartEntry = '{#Name}';
  LongestWait = 20000;
  ShortWait = 100;

var
  IsInstalled: Boolean;

function IsGiven(const Wanted: String): Boolean;
var
  Number: Integer;
begin
  Result := False;
  for Number := 1 to ParamCount do
    if CompareText(ParamStr(Number), Wanted) = 0 then
      Result := True;
end;

{ Serenade itself started this installer and has ended for it. }
function IsUpdate: Boolean;
begin
  Result := IsGiven('/UPDATE');
end;

{ Windows does not let anybody write to the file of a running program. }
function IsRunning(const FileName: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if FileExists(FileName) then
    try
      Stream := TFileStream.Create(FileName, fmOpenReadWrite or fmShareExclusive);
      Stream.Free;
    except
      Result := True;
    end;
end;

function CloseSerenade: Boolean;
var
  App, Player: String;
  Code, Waited: Integer;
begin
  App := ExpandConstant('{app}\{#Program}');
  Player := ExpandConstant('{app}\{#Helper}');
  if IsRunning(App) then
    Exec(App, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Waited := 0;
  while (IsRunning(App) or IsRunning(Player)) and (Waited < LongestWait) do
  begin
    Sleep(ShortWait);
    Waited := Waited + ShortWait;
  end;
  Result := Waited < LongestWait;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if not CloseSerenade then
    Result := 'Serenade is still running. Close it, also next to the clock, and try again.';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    IsInstalled := True;
end;

{ An update that was not installed leaves the old version, which goes on. }
procedure DeinitializeSetup;
var
  Code: Integer;
begin
  if IsUpdate and not IsInstalled then
    Exec(ExpandConstant('{param:DIR}\{#Program}'), ExpandConstant('{param:START|}'), '', SW_SHOWNORMAL, ewNoWait, Code);
end;

procedure ForgetStartEntry;
var
  Command: String;
begin
  if RegQueryStringValue(HKEY_CURRENT_USER, StartEntries, StartEntry, Command)
    and (Pos(Lowercase(ExpandConstant('{app}\')), Lowercase(Command)) > 0) then
  begin
    RegDeleteValue(HKEY_CURRENT_USER, StartEntries, StartEntry);
    RegDeleteValue(HKEY_CURRENT_USER, StartSwitches, StartEntry);
  end;
end;

function WantsNoData: Boolean;
begin
  if UninstallSilent then
    Result := IsGiven('/DELETEDATA')
  else
    Result := MsgBox('Delete your settings, sign-ins and saved songs too?' + #13#10#13#10
      + 'Keep them if you want to install Serenade again. Your playlists and likes on YouTube '
      + 'stay in any case.', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if (CurUninstallStep = usUninstall) and not CloseSerenade then
    RaiseException('Serenade is still running. Close it, also next to the clock, and try again.');
  if CurUninstallStep = usPostUninstall then
  begin
    ForgetStartEntry;
    if WantsNoData then
    begin
      DelTree(ExpandConstant('{localappdata}\{#Name}'), True, True, True);
      DelTree(ExpandConstant('{userappdata}\{#Name}'), True, True, True);
    end;
  end;
end;
