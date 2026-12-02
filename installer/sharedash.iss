; ShareDash Windows Installer Backend (Inno Setup 6.5+)
; Driven silently by sharedash-setup.exe (GPUI Setup UI) or run directly.

#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif

[Setup]
AppId={{B4E7F26C-9D31-4B8F-A123-7C85B2D4E901}
AppName=ShareDash
AppVersion={#MyAppVersion}
AppVerName=ShareDash {#MyAppVersion}
AppPublisher=ShareDash
AppPublisherURL=https://github.com/SamSunny4/ShareDash
AppSupportURL=https://github.com/SamSunny4/ShareDash/issues
AppUpdatesURL=https://github.com/SamSunny4/ShareDash/releases
DefaultDirName={autopf}\ShareDash
DefaultGroupName=ShareDash
AllowNoIcons=yes
LicenseFile=..\LICENSE
SetupIconFile=..\assets\sharedash.ico
UninstallDisplayIcon={app}\sharedash-gui.exe
UninstallDisplayName=ShareDash {#MyAppVersion}
WizardStyle=modern
WizardImageFile=..\assets\installer-wizard.png
WizardSmallImageFile=..\assets\installer-small.png
WizardImageBackColor=$2C1C10
WizardSmallImageBackColor=$2C1C10
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
RestartApplications=yes
ChangesEnvironment=yes
ChangesAssociations=yes
OutputDir=..\target\installer
OutputBaseFilename=ShareDash-Backend

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "contextmenu"; Description: "Add 'Share via ShareDash' to Explorer right-click menu (files && folders)"; GroupDescription: "Windows Integration:"
Name: "sendto"; Description: "Add ShareDash to Explorer 'Send to' menu"; GroupDescription: "Windows Integration:"
Name: "firewall"; Description: "Configure Windows Defender Firewall (TCP 54321, 54325 && UDP 54320 on all profiles)"; GroupDescription: "Network && Firewall Access:"
Name: "firewall_private"; Description: "Configure Windows Defender Firewall on Private networks only"; GroupDescription: "Network && Firewall Access:"; Flags: unchecked
Name: "desktopicon"; Description: "Create a Desktop shortcut"; GroupDescription: "Shortcuts:"
Name: "addtopath"; Description: "Add ShareDash CLI (sharedash.exe) to system PATH"; GroupDescription: "System:"
Name: "autostart"; Description: "Launch ShareDash automatically when signing in to Windows"; GroupDescription: "Startup:"; Flags: unchecked

[Files]
Source: "..\target\release\sharedash-gui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\sharedash.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\DESKTOP_GUIDE.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\ShareDash"; Filename: "{app}\sharedash-gui.exe"; IconFilename: "{app}\sharedash-gui.exe"; Comment: "Launch ShareDash Multipath File Transfer"
Name: "{group}\ShareDash Desktop Guide"; Filename: "{app}\DESKTOP_GUIDE.md"
Name: "{group}\Uninstall ShareDash"; Filename: "{uninstallexe}"
Name: "{autodesktop}\ShareDash"; Filename: "{app}\sharedash-gui.exe"; IconFilename: "{app}\sharedash-gui.exe"; Tasks: desktopicon
Name: "{usersendto}\ShareDash"; Filename: "{app}\sharedash-gui.exe"; IconFilename: "{app}\sharedash-gui.exe"; Tasks: sendto

[Registry]
; Classic Explorer right-click "Share via ShareDash" for all files
Root: HKLM; Subkey: "Software\Classes\*\shell\ShareDash"; ValueType: string; ValueName: ""; ValueData: "Share via ShareDash"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\*\shell\ShareDash"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\sharedash-gui.exe"",0"; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\*\shell\ShareDash\command"; ValueType: string; ValueName: ""; ValueData: """{app}\sharedash-gui.exe"" ""%1"""; Tasks: contextmenu

; Classic Explorer right-click "Share via ShareDash" for folders
Root: HKLM; Subkey: "Software\Classes\Directory\shell\ShareDash"; ValueType: string; ValueName: ""; ValueData: "Share via ShareDash"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\Directory\shell\ShareDash"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\sharedash-gui.exe"",0"; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\Directory\shell\ShareDash\command"; ValueType: string; ValueName: ""; ValueData: """{app}\sharedash-gui.exe"" ""%1"""; Tasks: contextmenu

; Optional Windows startup entry
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "ShareDash"; ValueData: """{app}\sharedash-gui.exe"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\sharedash-gui.exe"; Description: "{cm:LaunchProgram,ShareDash}"; Flags: nowait postinstall skipifsilent

[Code]
const
  EnvSubkey = 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment';

var
  LastReportedPct: Integer;

procedure WriteStatus(Percent: Integer; const Msg: String);
var
  StatusPath: String;
begin
  StatusPath := ExpandConstant('{param:STATUSFILE|}');
  if StatusPath = '' then
    Exit;
  if Percent < LastReportedPct then
    Percent := LastReportedPct;
  LastReportedPct := Percent;
  SaveStringToFile(StatusPath, IntToStr(Percent) + '|' + Msg, False);
end;

procedure RunHidden(const FileName, Params: String);
var
  Rc: Integer;
begin
  Exec(FileName, Params, '', SW_HIDE, ewWaitUntilTerminated, Rc);
end;

procedure StopRunningInstances();
begin
  RunHidden('taskkill.exe', '/IM sharedash-gui.exe /T');
  Sleep(350);
  RunHidden('taskkill.exe', '/F /IM sharedash-gui.exe /T');
  RunHidden('taskkill.exe', '/F /IM sharedash.exe /T');
end;

procedure RemoveFirewallRules();
begin
  RunHidden('netsh.exe', 'advfirewall firewall delete rule name="ShareDash Desktop (Inbound)"');
  RunHidden('netsh.exe', 'advfirewall firewall delete rule name="ShareDash Desktop (Outbound)"');
  RunHidden('netsh.exe', 'advfirewall firewall delete rule name="ShareDash CLI (Inbound)"');
  RunHidden('netsh.exe', 'advfirewall firewall delete rule name="ShareDash CLI (Outbound)"');
  RunHidden('netsh.exe', 'advfirewall firewall delete rule name="ShareDash HTTP & Telemetry (TCP 54321 In)"');
  RunHidden('netsh.exe', 'advfirewall firewall delete rule name="ShareDash HTTP & Telemetry (TCP 54321 Out)"');
  RunHidden('netsh.exe', 'advfirewall firewall delete rule name="ShareDash Discovery (UDP 54320 In)"');
  RunHidden('netsh.exe', 'advfirewall firewall delete rule name="ShareDash Discovery (UDP 54320 Out)"');
  RunHidden('netsh.exe', 'advfirewall firewall delete rule name="ShareDash ADB Bridge (TCP 54325 In)"');
  RunHidden('netsh.exe', 'advfirewall firewall delete rule name="ShareDash ADB Bridge (TCP 54325 Out)"');
end;

procedure AddFirewallRules(const ProfileScope: String);
var
  GuiExe, CliExe: String;
begin
  RemoveFirewallRules();
  GuiExe := ExpandConstant('{app}\sharedash-gui.exe');
  CliExe := ExpandConstant('{app}\sharedash.exe');

  RunHidden('netsh.exe', 'advfirewall firewall add rule name="ShareDash Desktop (Inbound)" dir=in action=allow program="' + GuiExe + '" enable=yes profile=' + ProfileScope);
  RunHidden('netsh.exe', 'advfirewall firewall add rule name="ShareDash Desktop (Outbound)" dir=out action=allow program="' + GuiExe + '" enable=yes profile=' + ProfileScope);
  RunHidden('netsh.exe', 'advfirewall firewall add rule name="ShareDash CLI (Inbound)" dir=in action=allow program="' + CliExe + '" enable=yes profile=' + ProfileScope);
  RunHidden('netsh.exe', 'advfirewall firewall add rule name="ShareDash CLI (Outbound)" dir=out action=allow program="' + CliExe + '" enable=yes profile=' + ProfileScope);

  RunHidden('netsh.exe', 'advfirewall firewall add rule name="ShareDash HTTP & Telemetry (TCP 54321 In)" dir=in action=allow protocol=TCP localport=54321 enable=yes profile=' + ProfileScope);
  RunHidden('netsh.exe', 'advfirewall firewall add rule name="ShareDash HTTP & Telemetry (TCP 54321 Out)" dir=out action=allow protocol=TCP remoteport=54321 enable=yes profile=' + ProfileScope);
  RunHidden('netsh.exe', 'advfirewall firewall add rule name="ShareDash Discovery (UDP 54320 In)" dir=in action=allow protocol=UDP localport=54320 enable=yes profile=' + ProfileScope);
  RunHidden('netsh.exe', 'advfirewall firewall add rule name="ShareDash Discovery (UDP 54320 Out)" dir=out action=allow protocol=UDP remoteport=54320 enable=yes profile=' + ProfileScope);
  RunHidden('netsh.exe', 'advfirewall firewall add rule name="ShareDash ADB Bridge (TCP 54325 In)" dir=in action=allow protocol=TCP localport=54325 enable=yes profile=' + ProfileScope);
  RunHidden('netsh.exe', 'advfirewall firewall add rule name="ShareDash ADB Bridge (TCP 54325 Out)" dir=out action=allow protocol=TCP remoteport=54325 enable=yes profile=' + ProfileScope);
end;

procedure AddDirToSystemPath(const DirPath: String);
var
  OldPath, UpperOld, UpperDir: String;
begin
  if not RegQueryStringValue(HKEY_LOCAL_MACHINE, EnvSubkey, 'Path', OldPath) then
    Exit;
  UpperOld := ';' + Uppercase(OldPath) + ';';
  UpperDir := ';' + Uppercase(DirPath) + ';';
  if Pos(UpperDir, UpperOld) > 0 then
    Exit;
  if (OldPath <> '') and (OldPath[Length(OldPath)] <> ';') then
    OldPath := OldPath + ';';
  RegWriteExpandStringValue(HKEY_LOCAL_MACHINE, EnvSubkey, 'Path', OldPath + DirPath);
end;

procedure RemoveDirFromSystemPath(const DirPath: String);
var
  OldPath, NewPath, P, UpperDir: String;
  SepPos: Integer;
begin
  if not RegQueryStringValue(HKEY_LOCAL_MACHINE, EnvSubkey, 'Path', OldPath) then
    Exit;
  UpperDir := Uppercase(DirPath);
  NewPath := '';
  while OldPath <> '' do
  begin
    SepPos := Pos(';', OldPath);
    if SepPos > 0 then
    begin
      P := Copy(OldPath, 1, SepPos - 1);
      Delete(OldPath, 1, SepPos);
    end
    else
    begin
      P := OldPath;
      OldPath := '';
    end;
    if (P <> '') and (Uppercase(P) <> UpperDir) then
    begin
      if NewPath <> '' then
        NewPath := NewPath + ';';
      NewPath := NewPath + P;
    end;
  end;
  RegWriteExpandStringValue(HKEY_LOCAL_MACHINE, EnvSubkey, 'Path', NewPath);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  LastReportedPct := 0;
  WriteStatus(10, 'Preparing installation and stopping any active ShareDash process...');
  StopRunningInstances();
  Result := '';
end;

procedure CurInstallProgressChanged(CurProgress, MaxProgress: Integer);
var
  Pct: Integer;
begin
  if MaxProgress > 0 then
  begin
    Pct := 20 + (CurProgress * 50) div MaxProgress;
    WriteStatus(Pct, 'Installing ShareDash binaries...');
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then
  begin
    WriteStatus(20, 'Installing ShareDash binaries...');
  end
  else if CurStep = ssPostInstall then
  begin
    if WizardIsTaskSelected('contextmenu') then
      WriteStatus(74, 'Registering "Share via ShareDash" Explorer menu...');

    if WizardIsTaskSelected('firewall') then
    begin
      WriteStatus(82, 'Configuring Windows Defender Firewall (TCP 54321, 54325 & UDP 54320)...');
      AddFirewallRules('any');
    end
    else if WizardIsTaskSelected('firewall_private') then
    begin
      WriteStatus(82, 'Configuring Windows Defender Firewall (Private networks)...');
      AddFirewallRules('private');
    end;

    if WizardIsTaskSelected('addtopath') then
    begin
      WriteStatus(92, 'Updating system PATH for ShareDash CLI...');
      AddDirToSystemPath(ExpandConstant('{app}'));
    end;

    WriteStatus(100, 'ShareDash installation complete!');
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    StopRunningInstances();
    RemoveFirewallRules();
    RemoveDirFromSystemPath(ExpandConstant('{app}'));
  end;
end;
