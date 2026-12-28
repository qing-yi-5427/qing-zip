Unicode true
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "Sections.nsh"
!include "x64.nsh"
!ifndef VERSION
!define VERSION "0.18.0"
!endif
!ifndef STAGING
!define STAGING "..\dist\qing-zip-${VERSION}-portable"
!endif
!ifdef ARM64_PAYLOAD
!define PRODUCT_KEY "qing-zip-arm64"
!define PRODUCT_LABEL "qing-zip (ARM64)"
!else
!define PRODUCT_KEY "qing-zip"
!define PRODUCT_LABEL "qing-zip"
; The installed version is checked at runtime before offering migration.
!define V01220_RETIRED_REVIEW
!endif
Name "${PRODUCT_LABEL}"
!ifndef OUTPUT
!define OUTPUT "..\dist\qing-zip-${VERSION}-setup.exe"
!endif
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\${PRODUCT_KEY}"
InstallDirRegKey HKCU "Software\${PRODUCT_KEY}\Installer" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetCompressorDictSize 32
Icon "..\obz-gui\icons\icon.ico"
UninstallIcon "..\obz-gui\icons\icon.ico"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "qing-zip"
VIAddVersionKey "FileDescription" "qing-zip 安装程序"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "qing-zip contributors"
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "..\LICENSE"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\qing-zip.exe"
!define MUI_FINISHPAGE_RUN_NOTCHECKED
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"
Function .onInit
!ifdef ARM64_PAYLOAD
 ${IfNot} ${IsNativeARM64}
  SetErrorLevel 1633
  IfSilent +2
  MessageBox MB_ICONSTOP "This build requires Windows on ARM64."
  Abort
 ${EndIf}
!else
 ${IfNot} ${RunningX64}
  MessageBox MB_ICONSTOP "qing-zip 需要 64 位 Windows。"
  Abort
 ${EndIf}
!endif
 SetShellVarContext current
 SetRegView 64
 Call SetCompressionDefault
FunctionEnd
Function un.onInit
 SetShellVarContext current
 SetRegView 64
FunctionEnd
!macro InstallShortcut SLOT TARGET
 InitPluginsDir
 CreateShortCut "$PLUGINSDIR\${SLOT}.lnk" "${TARGET}"
 ExecWait '$\"$INSTDIR\qing-zip.exe$\" --install-owned-shortcut ${SLOT} $\"$PLUGINSDIR\${SLOT}.lnk$\"' $0
 ${If} ${Errors}
 ${OrIf} $0 != 0
  DetailPrint "无法创建快捷方式：${SLOT}"
 ${EndIf}
!macroend
Section "qing-zip（必需）" Main
 SectionIn RO
 SetOutPath "$INSTDIR"
 ; The portable allowlist supplies this executable on both x64 and ARM64.
 ; Its generated RemoveShippedFile entry also handles locked-file uninstall errors.
 !if /FileExists "${STAGING}\obz-worker.exe"
 !else
  !error "Missing required archive worker in package staging"
 !endif
!ifdef V01220_RETIRED_REVIEW
 ClearErrors
!endif
 File /r "${STAGING}\*"
!ifdef V01220_RETIRED_REVIEW
 ; The new helper moves only the files individually confirmed by the user.
 IfErrors legacy_review_done
 IfSilent legacy_review_done
 ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_KEY}" "DisplayVersion"
 ClearErrors
 StrCmp $0 "0.12.20" 0 legacy_review_done
 ExecWait '$\"$INSTDIR\qing-zip.exe$\" --review-retired-install-files' $0
 IfErrors legacy_review_failed
 StrCmp $0 0 legacy_review_done
 legacy_review_failed:
 DetailPrint "无法完成旧版文件检查。未确认的文件保留在原位置。"
 ClearErrors
 legacy_review_done:
!endif
 WriteUninstaller "$INSTDIR\Uninstall.exe"
 CreateDirectory "$SMPROGRAMS\${PRODUCT_KEY}"
 !insertmacro InstallShortcut start "$INSTDIR\qing-zip.exe"
 ; Offer supported file types in Open With. Never choose a Windows default.
 nsExec::ExecToLog '$\"$INSTDIR\qing-zip.exe$\" --install-open-with'
 Pop $0
 ${If} $0 != 0
  DetailPrint "未能注册 Windows 打开方式，可在程序的文件关联设置中重试。"
 ${EndIf}
 ; Upgrade only an existing single-folder verb belonging to this copy.
 nsExec::ExecToLog '$\"$INSTDIR\qing-zip.exe$\" --upgrade-folder-menu'
 Pop $0
 ${If} $0 != 0
  DetailPrint "原有文件夹压缩入口未能更新。"
 ${EndIf}
 !insertmacro InstallShortcut uninstall "$INSTDIR\Uninstall.exe"
 WriteRegStr HKCU "Software\${PRODUCT_KEY}\Installer" "InstallDir" "$INSTDIR"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_KEY}" "DisplayName" "${PRODUCT_LABEL}"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_KEY}" "DisplayVersion" "${VERSION}"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_KEY}" "DisplayIcon" "$INSTDIR\qing-zip.exe,0"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_KEY}" "InstallLocation" "$INSTDIR"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_KEY}" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_KEY}" "QuietUninstallString" '$\"$INSTDIR\Uninstall.exe$\" /S'
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_KEY}" "URLInfoAbout" "https://github.com/qing-yi-5427/qing-zip"
 WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_KEY}" "NoModify" 1
 WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_KEY}" "NoRepair" 1
SectionEnd
Section /o "桌面快捷方式" Desktop
 !insertmacro InstallShortcut desktop "$INSTDIR\qing-zip.exe"
SectionEnd
Section /o "启用右键压缩（多选文件和文件夹）" Compress
 nsExec::ExecToLog '$\"$INSTDIR\qing-zip.exe$\" --register-compression-menus'
 Pop $0
 ${If} $0 != 0
  DetailPrint "未能启用全部右键压缩入口，可在程序设置中重试。"
 ${EndIf}
SectionEnd
Function SetCompressionDefault
 ; An upgrade must not re-enable a verb the user switched off.
 ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_KEY}" "DisplayVersion"
 ReadRegStr $1 HKCU "Software\Classes\*\shell\qing-zip-compress-files" "QingZipExecutable"
 ReadRegStr $2 HKCU "Software\Classes\Directory\shell\qing-zip-compress\command" ""
 ${If} $0 == ""
 ${AndIf} $1 == ""
 ${AndIf} $2 == ""
  !insertmacro SelectSection ${Compress}
 ${EndIf}
 ClearErrors
FunctionEnd
Section /o "资源管理器右键入口（打开和一键解压）" Shell
 nsExec::ExecToLog '$\"$INSTDIR\obz.exe$\" shell-enable $\"$INSTDIR\qing-zip.exe$\"'
 Pop $0
 ${If} $0 != 0
  MessageBox MB_ICONEXCLAMATION "右键入口未能注册，可稍后在程序设置中重试。"
 ${EndIf}
 nsExec::ExecToLog '$\"$INSTDIR\qing-zip.exe$\" --register-quick-menu'
 Pop $0
 ${If} $0 != 0
  MessageBox MB_ICONEXCLAMATION "一键解压入口未能注册，可稍后在程序设置中重试。"
 ${EndIf}
SectionEnd
Var UninstallLog
Var RequiredFileFailed
Function un.LogIssue
 Exch $R8
 Push $R9
 DetailPrint "$R8"
 ${If} $UninstallLog == ""
  GetTempFileName $UninstallLog
  FileOpen $R9 "$UninstallLog" w
  FileWriteUTF16LE /BOM $R9 "qing-zip uninstall $\r$\n"
  FileClose $R9
  DetailPrint "卸载日志：$UninstallLog"
 ${EndIf}
 FileOpen $R9 "$UninstallLog" a
 FileSeek $R9 0 END
 FileWriteUTF16LE $R9 "$R8$\r$\n"
 FileClose $R9
 Pop $R9
 Pop $R8
FunctionEnd
!macro RemoveShippedFile NAME
 Delete "$INSTDIR\${NAME}"
 ${If} ${FileExists} "$INSTDIR\${NAME}"
  StrCpy $RequiredFileFailed 1
  Push "[required-file] 无法移除程序文件：$INSTDIR\${NAME}"
  Call un.LogIssue
 ${EndIf}
!macroend
Section "Uninstall"
 ; The desktop binary derives its own path and removes matching candidates after verifying their ownership.
 ReadRegStr $0 HKCU "Software\OpenArchive\Associations" "ManagedBy"
 ReadRegStr $1 HKCU "Software\Classes\OpenArchive.Archive\shell\open\command" ""
 ${If} $0 == "OpenArchive.Associations.v1"
 ${AndIf} $1 == '$\"$INSTDIR\qing-zip.exe$\" $\"%1$\"'
  nsExec::ExecToStack '$\"$INSTDIR\qing-zip.exe$\" --unregister-owned-associations'
  Pop $0
  Pop $1
  ${If} $0 != "0"
   Push "[optional-associations] 未清理无法核对的文件关联，继续卸载。($0) $1"
   Call un.LogIssue
  ${EndIf}
 ${EndIf}
 ReadRegStr $0 HKCU "Software\Classes\CLSID\{B1031E9C-F2AA-4658-8932-E2596415A942}\LocalServer32" ""
 ${If} $0 == '$\"$INSTDIR\qing-zip.exe$\" --shell-compress-server'
  nsExec::ExecToStack '$\"$INSTDIR\qing-zip.exe$\" --unregister-compress-menu'
  Pop $0
  Pop $1
  ${If} $0 != "0"
   Push "[optional-compress-menu] 文件压缩右键入口无法清理，继续卸载。($0) $1"
   Call un.LogIssue
  ${EndIf}
 ${EndIf}
 ReadRegStr $0 HKCU "Software\Classes\*\shell\qing-zip-quick-extract" "QingZipExecutable"
 ${If} $0 == "$INSTDIR\qing-zip.exe"
  nsExec::ExecToStack '$\"$INSTDIR\qing-zip.exe$\" --unregister-quick-menu'
  Pop $0
  Pop $1
  ${If} $0 != "0"
   Push "[optional-quick-menu] 一键解压入口无法清理，继续卸载。($0) $1"
   Call un.LogIssue
  ${EndIf}
 ${EndIf}
 ReadRegStr $0 HKCU "Software\Classes\*\shell\qing-zip\command" ""
 ${If} $0 == '$\"$INSTDIR\qing-zip.exe$\" $\"%1$\"'
  DeleteRegKey HKCU "Software\Classes\*\shell\qing-zip"
 ${EndIf}
 ReadRegStr $0 HKCU "Software\Classes\Directory\shell\qing-zip-compress\command" ""
 ${If} $0 == '$\"$INSTDIR\qing-zip.exe$\" --compress-folder $\"%1$\"'
  nsExec::ExecToStack '$\"$INSTDIR\qing-zip.exe$\" --unregister-folder-menu'
  Pop $0
  Pop $1
  ${If} $0 != "0"
   Push "[optional-folder-menu] 文件夹压缩入口无法清理，继续卸载。($0) $1"
   Call un.LogIssue
  ${EndIf}
 ${EndIf}
 ${If} ${FileExists} "$INSTDIR\qing-zip.exe"
  nsExec::ExecToStack '$\"$INSTDIR\qing-zip.exe$\" --uninstall-owned-shortcuts'
  Pop $0
  Pop $1
  ${If} $0 != "0"
   Push "[optional-shortcuts] 部分快捷方式无法核对或移除，已保留，继续卸载。($0) $1"
   Call un.LogIssue
  ${EndIf}
 ${Else}
  ReadRegStr $0 HKCU "Software\${PRODUCT_KEY}\Installer" "InstallDir"
  ${If} $0 == "$INSTDIR"
   Push "[optional-shortcuts] 程序不存在，无法核对快捷方式，继续卸载。"
   Call un.LogIssue
  ${EndIf}
 ${EndIf}
 StrCpy $RequiredFileFailed 0
 ; Delete only shipped files. Archives or other files the user placed here survive.
 !include "${STAGING}.uninstall-files.nsh"
 ${If} $RequiredFileFailed != 0
  SetErrorLevel 1
  IfSilent +2
  MessageBox MB_ICONEXCLAMATION "部分程序文件仍在使用。关闭占用后可重试。日志：$UninstallLog"
  Abort
 ${EndIf}
 Delete "$INSTDIR\Uninstall.exe"
 RMDir "$INSTDIR"
 RMDir "$SMPROGRAMS\${PRODUCT_KEY}"
 ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_KEY}" "InstallLocation"
 ${If} $0 == "$INSTDIR"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_KEY}"
 ${EndIf}
 ReadRegStr $0 HKCU "Software\${PRODUCT_KEY}\Installer" "InstallDir"
 ${If} $0 == "$INSTDIR"
  DeleteRegKey HKCU "Software\${PRODUCT_KEY}\Installer"
 ${EndIf}
SectionEnd
