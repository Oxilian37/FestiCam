; Installateur Windows du programme d'essai des téléphones (Inno Setup 6).
; Attend dans dist\windows : essai-telephones.exe, adb et le dossier licences.

#ifndef Version
  #define Version "0.0.0"
#endif

[Setup]
AppId={{B7C1E0D4-2B0C-4B8E-9B43-7E0E5B1E9C52}
AppName=FestiCam, essai des téléphones
AppVersion={#Version}
AppPublisher=Jautrou Lilian
DefaultDirName={autopf}\FestiCam Essai Telephones
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\..\dist
OutputBaseFilename=FestiCam-Essai-Telephones
UninstallDisplayIcon={app}\essai-telephones.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"

[Files]
Source: "..\..\dist\windows\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\FestiCam, essai des téléphones"; Filename: "{app}\essai-telephones.exe"
Name: "{autodesktop}\FestiCam, essai des téléphones"; Filename: "{app}\essai-telephones.exe"

[Run]
Filename: "{app}\essai-telephones.exe"; Description: "Lancer l'essai"; Flags: nowait postinstall skipifsilent

[Code]
{ adb laisse un serveur en marche, qui verrouille ses propres fichiers. }
procedure ArreterAdb;
var
  Code: Integer;
begin
  if FileExists(ExpandConstant('{app}\adb.exe')) then
    Exec(ExpandConstant('{app}\adb.exe'), 'kill-server', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  ArreterAdb;
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    ArreterAdb;
end;
