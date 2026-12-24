; The installer of Navette for Windows, made with Inno Setup.
; iscc /DVersion=1.2.3 /DProgram=<path of navette.exe> /O<folder> navette.iss
;
; It installs for this account only, where programs of one person go: no administrator is needed, now or for the
; updates that Navette does by itself.

#ifndef Version
  #error Version is missing
#endif
#ifndef Program
  #define Program "..\..\target\release\navette.exe"
#endif

[Setup]
; Also in src/integration.rs. It never changes.
AppId={{7B0E3C52-6C0B-4B0E-9C55-2B7F0E5A4D11}
AppName=Navette
AppVersion={#Version}
AppVerName=Navette
AppPublisher=JibrilFr
AppPublisherURL=https://github.com/JibrilFr/navette
AppSupportURL=https://github.com/JibrilFr/navette/issues
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
DefaultDirName={autopf}\Navette
DisableProgramGroupPage=yes
DisableDirPage=yes
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
SetupIconFile=..\ui\images\navette.ico
UninstallDisplayIcon={app}\Navette.exe
WizardStyle=modern dynamic
ShowLanguageDialog=auto
; Navette is asked to stop: see PrepareToInstall.
CloseApplications=no
Compression=lzma2/max
SolidCompression=yes
OutputBaseFilename=Navette-Setup

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"

[CustomMessages]
en.StillRuns=Navette is still running. Quit it with its icon near the clock, then try again.
fr.StillRuns=Navette est encore ouverte. Quitte-la avec son icône près de l’horloge, puis réessaie.
en.EraseData=Also erase what Navette keeps on this computer?%n%nIts link with your other devices, the recent exchanges and the settings would be lost. The files that you received stay.%n%nChoose No if you plan to install Navette again.
fr.EraseData=Effacer aussi ce que Navette garde sur cet ordinateur ?%n%nSon lien avec tes autres appareils, les échanges récents et les réglages seraient perdus. Les fichiers que tu as reçus restent.%n%nChoisis Non si tu comptes réinstaller Navette.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Program}"; DestDir: "{app}"; DestName: "Navette.exe"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Navette"; Filename: "{app}\Navette.exe"
Name: "{autodesktop}\Navette"; Filename: "{app}\Navette.exe"; Tasks: desktopicon

[Registry]
; Navette writes these by itself. They have no meaning once it is gone.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Navette"; Flags: dontcreatekey uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\*\shell\Navette"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Directory\shell\Navette"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\JibrilFr.Navette"; Flags: dontcreatekey uninsdeletekey
; If Navette is installed again, its first start puts them back.
Root: HKCU; Subkey: "Software\Navette"; ValueType: none; ValueName: "IsInstalled"; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{app}\Navette.exe"; Description: "{cm:LaunchProgram,Navette}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Left by an update.
Type: files; Name: "{app}\Navette.exe.old"
Type: files; Name: "{app}\Navette.exe.new"

[Code]
var
  ErasesData: Boolean;

{ Asks the Navette that runs to stop, wherever it was started from. Returns whether none runs anymore. }
function Quit(const Path: String): Boolean;
var
  Code: Integer;
begin
  Result := Exec(Path, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  { The new one always understands this, but a previous one may not. }
  ExtractTemporaryFile('Navette.exe');
  if not Quit(ExpandConstant('{tmp}\Navette.exe')) then
    Result := CustomMessage('StillRuns');
end;

function InitializeUninstall(): Boolean;
begin
  Result := True;
  if not UninstallSilent() then
    ErasesData := MsgBox(CustomMessage('EraseData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    Quit(ExpandConstant('{app}\Navette.exe'));
  if (CurUninstallStep = usPostUninstall) and ErasesData then begin
    DelTree(ExpandConstant('{localappdata}\Navette'), True, True, True);
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Navette');
  end;
end;
