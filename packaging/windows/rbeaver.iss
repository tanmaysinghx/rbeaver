; Inno Setup script. Compile with:
;   iscc /DVersion=0.1.0 /DExe=<path to rbeaver.exe> /DCli=<path to rbeaver-cli.exe> /DLicense=<text file> /O<output dir> packaging\windows\rbeaver.iss
#define Root SourcePath + "..\.."
; never change it: updates and uninstall find the installed copy by it
#define Id "6E0B1D5C-6C0B-4B5E-9C1F-5B7D3A0E52A4"

[Setup]
AppId={{{#Id}}
AppName=RBeaver
AppVersion={#Version}
AppVerName=RBeaver {#Version}
AppPublisher=Tanmay Singh
AppPublisherURL=https://tanmaysinghx.com
AppSupportURL=https://github.com/tanmaysinghx/rbeaver/issues
AppUpdatesURL=https://github.com/tanmaysinghx/rbeaver/releases
; installs for the current user, so it needs no administrator
PrivilegesRequired=lowest
DefaultDirName={autopf}\RBeaver
DisableProgramGroupPage=yes
DisableWelcomePage=no
; has to be accepted before anything is installed; package.ps1 puts it together. Silent updates don't show it
LicenseFile={#License}
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputBaseFilename=RBeaver-windows-x64-setup
SetupIconFile={#Root}\assets\icon\rbeaver.ico
UninstallDisplayIcon={app}\rbeaver.exe
WizardStyle=modern
SolidCompression=yes

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Exe}"; DestDir: "{app}"; DestName: "rbeaver.exe"; Flags: ignoreversion
Source: "{#Cli}"; DestDir: "{app}"; DestName: "rbeaver-cli.exe"; Flags: ignoreversion
Source: "{#Root}\LICENSE-MIT"; DestDir: "{app}"
Source: "{#Root}\LICENSE-APACHE"; DestDir: "{app}"
Source: "{#Root}\assets\fonts\Noto-LICENSE.txt"; DestDir: "{app}"

[Icons]
Name: "{autoprograms}\RBeaver"; Filename: "{app}\rbeaver.exe"
Name: "{autodesktop}\RBeaver"; Filename: "{app}\rbeaver.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\rbeaver.exe"; Description: "{cm:LaunchProgram,RBeaver}"; Flags: nowait postinstall skipifsilent
; RBeaver's own updater runs this installer silently with /relaunch=yes
Filename: "{app}\rbeaver.exe"; Flags: nowait; Check: Relaunch

[Code]
const
  Installed = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{{#Id}}_is1';

// Whether the installed version is this one or a newer one
function UpToDate(Have: String): Boolean;
var
  A, B: Int64;
begin
  Result := Have = '{#Version}';
  if not Result and StrToVersion(Have, A) and StrToVersion('{#Version}', B) then
    Result := ComparePackedVersion(A, B) >= 0;
end;

// The setup file is easily opened a second time: offer to start RBeaver instead of installing it again
function InitializeSetup: Boolean;
var
  Have, Exe: String;
  Code: Integer;
begin
  Result := True;
  if WizardSilent or not RegQueryStringValue(HKA, Installed, 'DisplayVersion', Have)
    or not RegQueryStringValue(HKA, Installed, 'InstallLocation', Exe) then
    Exit;
  Exe := AddBackslash(Exe) + 'rbeaver.exe';
  if not FileExists(Exe) or not UpToDate(Have) then
    Exit;
  case TaskDialogMsgBox('RBeaver ' + Have + ' is already installed',
    'You can start it from the Start menu. This setup file isn''t needed any more.',
    mbInformation, MB_YESNOCANCEL, ['&Open RBeaver', '&Install {#Version} anyway'], 0) of
    IDYES:
      begin
        Exec(Exe, '', '', SW_SHOWNORMAL, ewNoWait, Code);
        Result := False;
      end;
    IDCANCEL: Result := False;
  end;
end;

function Relaunch: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:relaunch|no}') = 'yes');
end;
