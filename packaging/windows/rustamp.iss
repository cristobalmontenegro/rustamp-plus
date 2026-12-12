; Instalador de RustAMP+ para Windows (Inno Setup 6).
; Compilar:  iscc /DVersion=0.2.0 /DSourceDir=<carpeta con rustamp.exe> rustamp.iss

#ifndef Version
  #define Version "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\target\release"
#endif

[Setup]
AppId={{6C1D4B8E-2F4A-4E7B-9B6A-52A1F0B3C9D1}
AppName=RustAMP+
AppVersion={#Version}
AppPublisher=RustAMP+
DefaultDirName={autopf}\RustAMP+
DefaultGroupName=RustAMP+
DisableProgramGroupPage=yes
PrivilegesRequiredOverridesAllowed=dialog
OutputBaseFilename=RustAMP-Plus-{#Version}-windows-x64-setup
SetupIconFile=..\..\crates\rustamp-app\assets\app-icon.ico
UninstallDisplayIcon={app}\rustamp.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\rustamp.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\NOTICE"; DestDir: "{app}"; DestName: "NOTICE.txt"; Flags: ignoreversion
Source: "..\..\THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSES\*"; DestDir: "{app}\LICENSES"; Flags: ignoreversion

[Icons]
Name: "{group}\RustAMP+"; Filename: "{app}\rustamp.exe"
Name: "{group}\{cm:UninstallProgram,RustAMP+}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\RustAMP+"; Filename: "{app}\rustamp.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\rustamp.exe"; Description: "{cm:LaunchProgram,RustAMP+}"; Flags: nowait postinstall skipifsilent
