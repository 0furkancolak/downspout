; The setup program for Windows, built with Inno Setup 6 by packaging/installers.sh.
; It installs for the current user, so Windows does not ask for an administrator.
#define Version GetEnv("APP_VERSION")
#define Folder GetEnv("APP_FOLDER")

[Setup]
; Never change it: Windows finds the installed app by it.
AppId={{CE7C57A9-5CCA-4712-9DFB-E2BFB3C387F9}
AppName=Downspout
AppVersion={#Version}
AppPublisher=The Downspout contributors
SourceDir=..\..
OutputDir=dist
OutputBaseFilename={#Folder}-setup
DefaultDirName={autopf}\Downspout
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
LicenseFile=LICENSE
SetupIconFile=packaging\windows\icon.ico
UninstallDisplayIcon={app}\downspout.exe
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
CloseApplications=yes
; Terminals learn of the new folder in PATH.
ChangesEnvironment=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "tr"; MessagesFile: "compiler:Languages\Turkish.isl"

[Files]
Source: "dist\{#Folder}\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{autoprograms}\Downspout"; Filename: "{app}\downspout.exe"

[Run]
Filename: "{app}\downspout.exe"; Description: "{cm:LaunchProgram,Downspout}"; Flags: nowait postinstall skipifsilent

[Registry]
; So that "downspout" works in a terminal.
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Check: IsNotInPath

[Code]
function PathOfUser: String;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', Result) then
    Result := '';
end;

function IsNotInPath: Boolean;
begin
  Result := Pos(';' + Lowercase(ExpandConstant('{app}')) + ';', ';' + Lowercase(PathOfUser) + ';') = 0;
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Path, Folder: String;
  Place: Integer;
begin
  if Step <> usPostUninstall then
    exit;
  Path := PathOfUser;
  Folder := ';' + ExpandConstant('{app}');
  { Only our own entry, and only as a whole one. }
  Place := Pos(Lowercase(Folder) + ';', Lowercase(Path) + ';');
  if Place > 0 then
  begin
    Delete(Path, Place, Length(Folder));
    RegWriteExpandStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', Path);
  end;
end;
