; Installateur Windows de FestiCam (Inno Setup 6).
; Attend dans dist\windows : festicam.exe, ffmpeg.exe, ffprobe.exe, adb, l'APK et le dossier licences.

#ifndef Version
  #define Version "0.0.0"
#endif

[Setup]
AppId={{6E0C3B0E-6D43-4B7C-9D50-2C6B5F1E7A41}
AppName=FestiCam
AppVersion={#Version}
AppPublisher=Jautrou Lilian
DefaultDirName={autopf}\FestiCam
DefaultGroupName=FestiCam
DisableProgramGroupPage=yes
; Installation pour l'utilisateur courant : aucun mot de passe administrateur demandé.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\..\dist
OutputBaseFilename=FestiCam-Installateur
SetupIconFile=..\..\assets\icones\festicam.ico
UninstallDisplayIcon={app}\festicam.exe
Compression=lzma2/max
SolidCompression=yes
; ffmpeg.exe et ffprobe.exe partagent presque tout leur contenu : un grand dictionnaire
; évite de le stocker deux fois.
LZMADictionarySize=131072
; Le compresseur 64 bits séparé peut allouer ce dictionnaire.
LZMAUseSeparateProcess=yes
WizardStyle=modern
CloseApplications=yes

[Languages]
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"

[Tasks]
Name: "bureau"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\..\dist\windows\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{group}\FestiCam"; Filename: "{app}\festicam.exe"
Name: "{autodesktop}\FestiCam"; Filename: "{app}\festicam.exe"; Tasks: bureau

[Run]
Filename: "{app}\festicam.exe"; Description: "{cm:LaunchProgram,FestiCam}"; Flags: nowait postinstall skipifsilent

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
