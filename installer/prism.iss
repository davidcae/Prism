; Builds PrismSetup.exe. GitHub runs this; see .github/workflows/release.yml.
#ifndef Version
  #define Version "0.0.0"
#endif

[Setup]
AppId={{7E1B3C52-9A4D-4F0B-8E6A-2D5C91B7A4F3}
AppName=Prism
AppVersion={#Version}
AppPublisher=davidcae
AppPublisherURL=https://github.com/davidcae/Prism
; Installs for one user, so Windows asks for no administrator password.
PrivilegesRequired=lowest
DefaultDirName={autopf}\Prism
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
InfoBeforeFile=before.txt
OutputDir=..\dist
OutputBaseFilename=PrismSetup
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
WizardStyle=modern
UninstallDisplayIcon={app}\prism.exe

[Files]
Source: "..\target\release\prism.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Prism"; Filename: "{app}\prism.exe"

[Run]
Filename: "{app}\prism.exe"; Description: "Start Prism now"; Flags: nowait postinstall skipifsilent

[Code]
const
  WM_CLOSE = 16;

procedure CloseWindows(Name: String);
var
  Window: HWND;
  Tries: Integer;
begin
  for Tries := 1 to 50 do
  begin
    Window := FindWindowByClassName(Name);
    if Window = 0 then break;
    PostMessage(Window, WM_CLOSE, 0, 0);
    Sleep(100);
  end;
end;

function InUse(Path: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if FileExists(Path) then
    try
      Stream := TFileStream.Create(Path, fmOpenReadWrite or fmShareExclusive);
      Stream.Free;
    except
      Result := True;
    end;
end;

{ A running copy locks its file. Closing the bar brings the Windows taskbar back,
  and a helper process stays until it has done that, so wait for it. It must
  never be killed. }
function ClosePrism: Boolean;
var
  Tries: Integer;
begin
  CloseWindows('PrismFiles');
  CloseWindows('PrismGlassTaskbar');
  for Tries := 1 to 100 do
  begin
    if not InUse(ExpandConstant('{app}\prism.exe')) then break;
    Sleep(100);
  end;
  Result := not InUse(ExpandConstant('{app}\prism.exe'));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not ClosePrism then
    Result := 'Prism is still running. Choose Exit Prism, then try again.';
end;

function InitializeUninstall: Boolean;
begin
  Result := ClosePrism;
  if not Result then
    SuppressibleMsgBox('Prism is still running. Choose Exit Prism, then try again.',
      mbError, MB_OK, IDOK);
end;

{ Remove "start at sign-in" if it points at the copy being uninstalled. }
procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Command: String;
begin
  if (Step = usPostUninstall)
    and RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Prism', Command)
    and (Pos(Lowercase(ExpandConstant('{app}\')), Lowercase(Command)) > 0) then
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Prism');
end;
