; NectAda All-in-One Windows 11 Installer (NSIS 3 / MUI2)
; Installs NectAda.exe, registers hardened Windows 11 Virtual Camera COM DLL
; (C:\Program Files\NectAda\nectada_vcam.dll), optionally installs the
; Local-Only USB Tether Guard, and writes a clean Add/Remove Programs Uninstaller.

Unicode True
ManifestDPIAware true
RequestExecutionLevel admin

!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

!ifndef APP_VERSION
  !define APP_VERSION "0.1.0"
!endif
!ifndef STAGE_DIR
  !define STAGE_DIR "..\target\installer-stage"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\target\release\NectAda-Setup-x64.exe"
!endif

!define APP_NAME "NectAda"
!define APP_PUBLISHER "walahow"
!define APP_URL "https://github.com/walahow/NectAda"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\NectAda"

Name "${APP_NAME} ${APP_VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$PROGRAMFILES64\NectAda"
InstallDirRegKey HKLM "Software\NectAda" "InstallDir"
BrandingText "${APP_NAME} ${APP_VERSION} · Local-Only USB Bridge"
SetCompressor /SOLID lzma

; Version resource metadata on the installer executable
VIProductVersion "${APP_VERSION}.0"
VIAddVersionKey "ProductName" "${APP_NAME}"
VIAddVersionKey "CompanyName" "${APP_PUBLISHER}"
VIAddVersionKey "FileDescription" "${APP_NAME} All-in-One Windows 11 Installer"
VIAddVersionKey "FileVersion" "${APP_VERSION}"
VIAddVersionKey "ProductVersion" "${APP_VERSION}"
VIAddVersionKey "LegalCopyright" "MIT License — ${APP_PUBLISHER}"

; MUI2 Configuration
!define MUI_ICON "${STAGE_DIR}\icon.ico"
!define MUI_UNICON "${STAGE_DIR}\icon.ico"
!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_SMALLDESC

!define MUI_WELCOMEPAGE_TITLE "Install NectAda ${APP_VERSION}"
!define MUI_WELCOMEPAGE_TEXT "NectAda turns your Android phone into an ultra-low-latency PC speaker, wideband microphone, 1080p30 Windows Virtual Camera, and OLED Macro Dock over Local-Only USB Tethering.$\r$\n$\r$\nThis installer sets up:$\r$\n  - NectAda Desktop App$\r$\n  - Hardened Windows 11 Virtual Camera (nectada_vcam.dll)$\r$\n  - Optional Local-Only USB Tether Guard$\r$\n$\r$\nClick Next to continue."

!define MUI_FINISHPAGE_TITLE "NectAda ${APP_VERSION} is ready"
!define MUI_FINISHPAGE_TEXT "NectAda and its Windows 11 Virtual Camera have been installed.$\r$\n$\r$\nTip: For Virtual Microphone routing (Phone -> PC), make sure free VB-Audio Virtual Cable is installed."
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "Launch NectAda"
!define MUI_FINISHPAGE_RUN_FUNCTION "LaunchNectAdaAsUser"
!define MUI_FINISHPAGE_LINK "Need Virtual Mic? Download free VB-Audio Virtual Cable"
!define MUI_FINISHPAGE_LINK_LOCATION "https://vb-audio.com/Cable/"

; Pages
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH

!insertmacro MUI_LANGUAGE "English"

; Launch NectAda at standard user integrity via explorer.exe (never elevated as Admin)
Function LaunchNectAdaAsUser
  Exec '"$WINDIR\explorer.exe" "$INSTDIR\NectAda.exe"'
FunctionEnd

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "NectAda requires 64-bit Windows 11 (x64)."
    Abort
  ${EndIf}
  SetRegView 64
FunctionEnd

Function un.onInit
  SetRegView 64
FunctionEnd

Section "NectAda Desktop & Virtual Camera (Required)" SecCore
  SectionIn RO
  SetShellVarContext all

  DetailPrint "Stopping any running NectAda instance..."
  nsExec::ExecToLog '"$SYSDIR\taskkill.exe" /F /IM NectAda.exe'
  Pop $0
  Sleep 400

  SetOutPath "$INSTDIR"
  File "${STAGE_DIR}\NectAda.exe"
  File "${STAGE_DIR}\nectada_vcam.dll"
  File "${STAGE_DIR}\install_tether_guard_admin.ps1"
  File "${STAGE_DIR}\uninstall_tether_guard_admin.ps1"

  DetailPrint "Applying hardened Program Files ACLs for Windows FrameServer (LOCAL SERVICE)..."
  nsExec::ExecToLog '"$SYSDIR\icacls.exe" "$INSTDIR" /inheritance:r /grant:r "NT AUTHORITY\SYSTEM:(OI)(CI)F" "BUILTIN\Administrators:(OI)(CI)F" "NT AUTHORITY\LOCAL SERVICE:(OI)(CI)RX" "BUILTIN\Users:(OI)(CI)RX"'
  Pop $0
  nsExec::ExecToLog '"$SYSDIR\icacls.exe" "$INSTDIR\nectada_vcam.dll" /inheritance:r /grant:r "NT AUTHORITY\SYSTEM:F" "BUILTIN\Administrators:F" "NT AUTHORITY\LOCAL SERVICE:RX" "BUILTIN\Users:RX"'
  Pop $0

  DetailPrint "Registering NectAda Windows 11 Virtual Camera COM DLL..."
  nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /s "$INSTDIR\nectada_vcam.dll"'
  Pop $0
  ${If} $0 != 0
    DetailPrint "WARNING: regsvr32 exited with code $0 (retrying once)..."
    Sleep 400
    nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /s "$INSTDIR\nectada_vcam.dll"'
    Pop $0
  ${EndIf}

  ; Remove legacy user-writable ProgramData DLL if present
  Delete "$COMMONPROGRAMDATA\NectAda\nectada_vcam.dll"

  ; Start Menu shortcuts (All Users)
  CreateDirectory "$SMPROGRAMS\NectAda"
  CreateShortcut "$SMPROGRAMS\NectAda\NectAda.lnk" "$INSTDIR\NectAda.exe" "" "$INSTDIR\NectAda.exe" 0
  CreateShortcut "$SMPROGRAMS\NectAda\Uninstall NectAda.lnk" "$INSTDIR\Uninstall.exe"

  ; Persist install metadata & Add/Remove Programs registration
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKLM "Software\NectAda" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKLM "${UNINST_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKLM "${UNINST_KEY}" "URLInfoAbout" "${APP_URL}"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\NectAda.exe,0"
  WriteRegStr HKLM "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKLM "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKLM "${UNINST_KEY}" "EstimatedSize" "$0"
SectionEnd

Section "Local-Only USB Tether Guard (Recommended)" SecGuard
  DetailPrint "Installing Local-Only USB Tether Guard..."
  nsExec::ExecToLog '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\install_tether_guard_admin.ps1"'
  Pop $0
  ${If} $0 != 0
    DetailPrint "Note: USB Tether Guard script exited with code $0 (can be toggled later inside NectAda)."
  ${EndIf}
SectionEnd

Section "Desktop Shortcut" SecDesktop
  SetShellVarContext all
  CreateShortcut "$DESKTOP\NectAda.lnk" "$INSTDIR\NectAda.exe" "" "$INSTDIR\NectAda.exe" 0
SectionEnd

; Component descriptions
!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} "Installs NectAda Desktop and registers the hardened Windows 11 Virtual Camera COM DLL in Program Files."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecGuard} "Automatically removes the default gateway on Android USB Tethering adapters so your PC keeps using its normal Wi-Fi/Ethernet instead of your phone's mobile data."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Adds a NectAda shortcut to the Windows Desktop."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  SetShellVarContext all

  DetailPrint "Stopping NectAda..."
  nsExec::ExecToLog '"$SYSDIR\taskkill.exe" /F /IM NectAda.exe'
  Pop $0
  Sleep 400

  DetailPrint "Unregistering NectAda Virtual Camera COM DLL..."
  IfFileExists "$INSTDIR\nectada_vcam.dll" 0 +3
    nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /u /s "$INSTDIR\nectada_vcam.dll"'
    Pop $0

  DetailPrint "Removing Local-Only USB Tether Guard (if installed)..."
  IfFileExists "$INSTDIR\uninstall_tether_guard_admin.ps1" 0 +3
    nsExec::ExecToLog '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\uninstall_tether_guard_admin.ps1"'
    Pop $0

  Delete "$DESKTOP\NectAda.lnk"
  Delete "$SMPROGRAMS\NectAda\NectAda.lnk"
  Delete "$SMPROGRAMS\NectAda\Uninstall NectAda.lnk"
  RMDir "$SMPROGRAMS\NectAda"

  Delete "$INSTDIR\NectAda.exe"
  Delete "$INSTDIR\nectada_vcam.dll"
  Delete "$INSTDIR\install_tether_guard_admin.ps1"
  Delete "$INSTDIR\uninstall_tether_guard_admin.ps1"
  Delete "$INSTDIR\nectada_tether_guard.ps1"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  DeleteRegKey HKLM "${UNINST_KEY}"
  DeleteRegKey HKLM "Software\NectAda"
SectionEnd
