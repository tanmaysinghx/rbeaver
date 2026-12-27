; Inno Setup script. Compile with:
;   iscc /DVersion=0.1.0 /DExe=<path to rbeaver.exe> /DCli=<path to rbeaver-cli.exe> /DLicense=<text file> /O<output dir> packaging\windows\rbeaver.iss
#define Root SourcePath + "..\.."

[Setup]
; never change AppId: updates and uninstall find the installed copy by it
AppId={{6E0B1D5C-6C0B-4B5E-9C1F-5B7D3A0E52A4}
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
function Relaunch: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:relaunch|no}') = 'yes');
end;
