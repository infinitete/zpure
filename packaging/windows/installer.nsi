Unicode true
RequestExecutionLevel user
Name "Zpurge"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\Zpurge"
SetCompressor /SOLID lzma
AllowSkipFiles off

!include "MUI2.nsh"
!include "x64.nsh"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Zpurge"
!define MUI_ICON "zpurge.ico"
!define MUI_UNICON "zpurge.ico"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\zpurge.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"

Function .onInit
    ${IfNot} ${RunningX64}
        MessageBox MB_ICONSTOP "Zpurge requires 64-bit Windows." /SD IDOK
        Abort
    ${EndIf}
FunctionEnd

Section "Zpurge"
    SetOutPath "$INSTDIR"
    File /oname=zpurge.exe "${BINARY}"
    File "..\LICENSE-LUCIDE"
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    CreateShortcut "$SMPROGRAMS\Zpurge.lnk" "$INSTDIR\zpurge.exe"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Zpurge"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\zpurge.exe"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
    WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
    ClearErrors
    Delete "$INSTDIR\zpurge.exe"
    IfErrors 0 +3
        MessageBox MB_ICONSTOP "请先退出 Zpurge / Close Zpurge before uninstalling." /SD IDOK
        Abort
    Delete "$SMPROGRAMS\Zpurge.lnk"
    Delete "$INSTDIR\LICENSE-LUCIDE"
    Delete "$INSTDIR\Uninstall.exe"
    RMDir "$INSTDIR"
    DeleteRegKey HKCU "${UNINSTALL_KEY}"
SectionEnd
