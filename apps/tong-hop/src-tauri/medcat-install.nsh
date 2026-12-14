; Keep the legacy PRODUCTNAME for both registry keys and shortcut discovery.
; All new presentation uses MedCat; the Tauri identifier and binary stay stable.
Caption "MedCat Setup"
UninstallCaption "MedCat Uninstall"
!define MUI_WELCOMEPAGE_TITLE "Cài đặt MedCat"

Var MedCatLegacyVerified
Var MedCatDefaultVerified
Var MedCatMoved

; Only accept the full, internally consistent Tauri NSIS registration. This
; does not run (or trust arguments from) the registered UninstallString.
!macro MedCatReadRegistration PATH RESULT
  StrCpy ${RESULT} 0
  ReadRegStr $0 SHCTX "${MANUPRODUCTKEY}" ""
  ReadRegStr $1 SHCTX "${UNINSTKEY}" "InstallLocation"
  ReadRegStr $2 SHCTX "${UNINSTKEY}" "UninstallString"
  ReadRegStr $3 SHCTX "${UNINSTKEY}" "MainBinaryName"
  ReadRegStr $4 SHCTX "${UNINSTKEY}" "Publisher"
  ReadRegStr $5 SHCTX "${UNINSTKEY}" "DisplayVersion"
  ${If} $0 == "${PATH}"
  ${AndIf} $1 == '$\"${PATH}$\"'
  ${AndIf} $2 == '$\"${PATH}\uninstall.exe$\"'
  ${AndIf} $3 == "${MAINBINARYNAME}.exe"
  ${AndIf} $4 == "${MANUFACTURER}"
  ${AndIf} $5 != ""
    !insertmacro MedCatFilesSafe "${PATH}" ${RESULT}
    ${If} ${RESULT} = 1
      ${IfNot} ${FileExists} "${PATH}\${MAINBINARYNAME}.exe"
      ${OrIfNot} ${FileExists} "${PATH}\uninstall.exe"
        StrCpy ${RESULT} 0
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

; 1 for absent (only ERROR_FILE_NOT_FOUND/ERROR_PATH_NOT_FOUND), 0 for
; anything else, including reparse points, files and inaccessible paths.
!macro MedCatPathAbsent PATH RESULT
  StrCpy ${RESULT} 0
  System::Call 'kernel32::GetFileAttributesW(w "${PATH}") i .r6 ?e'
  Pop $7
  ${If} $6 = -1
    ${If} $7 = 2
    ${OrIf} $7 = 3
      StrCpy ${RESULT} 1
    ${EndIf}
  ${EndIf}
!macroend

; Require a regular directory and protect the known payload names against
; junctions/symlinks. Unknown body contents are not traversed or removed.
!macro MedCatFilesSafe PATH RESULT
  StrCpy ${RESULT} 0
  System::Call 'kernel32::GetFileAttributesW(w "${PATH}") i .r6'
  IntOp $7 $6 & 0x410
  ${If} $6 <> -1
  ${AndIf} $7 = 0x10
    StrCpy ${RESULT} 1
    !insertmacro MedCatFileSafe "${PATH}\${MAINBINARYNAME}.exe" ${RESULT}
    !insertmacro MedCatFileSafe "${PATH}\uninstall.exe" ${RESULT}
    !insertmacro MedCatFileSafe "${PATH}\WebView2Loader.dll" ${RESULT}
  ${EndIf}
!macroend

!macro MedCatFileSafe PATH RESULT
  System::Call 'kernel32::GetFileAttributesW(w "${PATH}") i .r6 ?e'
  Pop $7
  ${If} $6 = -1
    ${If} $7 <> 2
    ${AndIf} $7 <> 3
      StrCpy ${RESULT} 0
    ${EndIf}
  ${Else}
    IntOp $7 $6 & 0x410
    ${If} $7 <> 0
      StrCpy ${RESULT} 0
    ${EndIf}
  ${EndIf}
!macroend

!macro MedCatSelectInstallPath
  !if "${INSTALLMODE}" == "currentUser"
    ${If} $INSTDIR == "$LOCALAPPDATA\${PRODUCTNAME}"
      !insertmacro MedCatReadRegistration "$LOCALAPPDATA\${PRODUCTNAME}" $MedCatLegacyVerified
      ${If} $MedCatLegacyVerified != 1
        ; Normal uninstall may leave the remembered default path while removing
        ; UninstallString. Do not treat leftover files as an installed MedCat.
        ReadRegStr $0 SHCTX "${UNINSTKEY}" "UninstallString"
        ${If} $0 == ""
          StrCpy $INSTDIR "$LOCALAPPDATA\MedCat"
        ${EndIf}
      ${EndIf}
    ${ElseIf} $INSTDIR == "$LOCALAPPDATA\MedCat"
      !insertmacro MedCatReadRegistration "$LOCALAPPDATA\MedCat" $MedCatDefaultVerified
    ${EndIf}
  !endif
!macroend

!macro MedCatAbort MESSAGE
  SetErrorLevel 1
  DetailPrint "${MESSAGE}"
  IfSilent +2 0
  MessageBox MB_OK|MB_ICONSTOP "${MESSAGE}"
  Abort
!macroend

!macro MedCatVerifyInstallPath
  !if "${INSTALLMODE}" == "currentUser"
    ; /D= and GUI custom paths are never redirected. Still protect the two
    ; specially handled defaults against unrecognized contents or redirection.
    ${If} $INSTDIR == "$LOCALAPPDATA\MedCat"
      !insertmacro MedCatPathAbsent "$INSTDIR" $8
      ${If} $8 = 1
        !insertmacro MedCatClaimInstallDirectory
      ${Else}
        ${If} $MedCatDefaultVerified != 1
          !insertmacro MedCatReadRegistration "$INSTDIR" $MedCatDefaultVerified
        ${EndIf}
        !insertmacro MedCatFilesSafe "$INSTDIR" $8
        ${If} $MedCatDefaultVerified != 1
        ${OrIf} $8 != 1
          !insertmacro MedCatAbort "Thư mục MedCat đã tồn tại hoặc không truy cập được. Không ghi đè; hãy chọn thư mục khác."
        ${EndIf}
      ${EndIf}
    ${ElseIf} $INSTDIR == "$LOCALAPPDATA\${PRODUCTNAME}"
      !insertmacro MedCatPathAbsent "$INSTDIR" $8
      ${If} $8 = 1
        !insertmacro MedCatClaimInstallDirectory
      ${Else}
        ${If} $MedCatLegacyVerified != 1
          !insertmacro MedCatReadRegistration "$INSTDIR" $MedCatLegacyVerified
        ${EndIf}
        !insertmacro MedCatFilesSafe "$INSTDIR" $8
        ${If} $MedCatLegacyVerified != 1
        ${OrIf} $8 != 1
          !insertmacro MedCatAbort "Không xác minh được thư mục Medinet Tổng hợp. Không ghi đè; hãy chọn thư mục khác."
        ${EndIf}
      ${EndIf}
    ${EndIf}
  !endif
!macroend

!macro MedCatClaimInstallDirectory
  ; CreateDirectoryW (unlike NSIS SetOutPath) fails if another process
  ; claimed the name since the absence check.
  System::Call 'kernel32::CreateDirectoryW(w "$INSTDIR", p 0) i .r8'
  ${If} $8 = 0
    !insertmacro MedCatAbort "Không tạo được thư mục cài MedCat. Không ghi đè; hãy chọn thư mục khác."
  ${EndIf}
!macroend

!macro MedCatRequireInstallSuccess
  ${If} ${Errors}
    !insertmacro MedCatAbort "Không thể ghi bộ cài MedCat. Không di chuyển thư mục cũ."
  ${EndIf}
!macroend

!macro MedCatWritePathValues
  WriteRegStr SHCTX "${MANUPRODUCTKEY}" "" "$INSTDIR"
  WriteRegStr SHCTX "${UNINSTKEY}" "InstallLocation" '$\"$INSTDIR$\"'
  WriteRegStr SHCTX "${UNINSTKEY}" "UninstallString" '$\"$INSTDIR\uninstall.exe$\"'
  WriteRegStr SHCTX "${UNINSTKEY}" "DisplayIcon" '$\"$INSTDIR\${MAINBINARYNAME}.exe$\"'
!macroend

!macro MedCatTryMoveInstall
  !if "${INSTALLMODE}" == "currentUser"
    ${If} $MedCatLegacyVerified = 1
    ${AndIf} $INSTDIR == "$LOCALAPPDATA\${PRODUCTNAME}"
    ${AndIf} $CmdLineInstallDir == ""
    ${AndIf} $WixUninstallKey == ""
      !insertmacro MedCatPathAbsent "$LOCALAPPDATA\MedCat" $8
      ${If} $8 = 1
        ; Both names are siblings; MoveFileW never replaces an existing path
        ; and cannot copy a directory cross-volume. Get installer CWD out first.
        SetOutPath "$TEMP"
        System::Call 'kernel32::MoveFileW(w "$INSTDIR", w "$LOCALAPPDATA\MedCat") i .r8'
        ${If} $8 != 0
          StrCpy $MedCatMoved "$INSTDIR"
          StrCpy $INSTDIR "$LOCALAPPDATA\MedCat"
          ClearErrors
          !insertmacro MedCatWritePathValues
          ${If} ${Errors}
            ; Keep the old executable path usable if registry handoff fails.
            System::Call 'kernel32::MoveFileW(w "$INSTDIR", w "$MedCatMoved") i .r8'
            ${If} $8 != 0
              StrCpy $INSTDIR "$MedCatMoved"
              !insertmacro MedCatWritePathValues
              !insertmacro MedCatAbort "Không cập nhật được đường dẫn cài đặt Windows. Thư mục đã được giữ tại vị trí cũ."
            ${EndIf}
            !insertmacro MedCatAbort "Không cập nhật được đường dẫn cài đặt Windows. Dữ liệu vẫn nguyên trong thư mục MedCat; liên hệ hỗ trợ."
          ${EndIf}
        ${EndIf}
        SetOutPath "$INSTDIR"
      ${EndIf}
      ${If} $MedCatMoved == ""
        DetailPrint "Không thể đổi tên thư mục MedCat an toàn. Đã cập nhật tại thư mục cũ."
      ${EndIf}
    ${EndIf}
  !endif
!macroend

!macro MedCatRetargetLink LINK
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
  ${If} $0 P<> 0
    ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1)'
    ${If} $1 P<> 0
      ${IPersistFile::Load} $1 '("${LINK}", ${STGM_READWRITE}) i.r2'
      ${If} $2 = 0
        ${IShellLink::SetPath} $0 '(w "$INSTDIR\${MAINBINARYNAME}.exe") i.r2'
        ${If} $2 = 0
          ${IShellLink::SetWorkingDirectory} $0 '(w "$INSTDIR") i.r2'
          ${If} $2 = 0
            ${IPersistFile::Save} $1 '("${LINK}",1)'
          ${EndIf}
        ${EndIf}
      ${EndIf}
      ${IUnknown::Release} $1 ""
    ${EndIf}
    ${IUnknown::Release} $0 ""
  ${EndIf}
!macroend

!macro MedCatRefreshLink LINK NEW_LINK
  ${If} $MedCatMoved != ""
    !insertmacro IsShortcutTarget "${LINK}" "$MedCatMoved\${MAINBINARYNAME}.exe"
    Pop $0
    ${If} $0 = 1
      !insertmacro MedCatRetargetLink "${LINK}"
    ${EndIf}
  ${EndIf}
  !insertmacro IsShortcutTarget "${LINK}" "$INSTDIR\${MAINBINARYNAME}.exe"
  Pop $0
  ${If} $0 = 1
    ${IfNot} ${FileExists} "${NEW_LINK}"
      Rename "${LINK}" "${NEW_LINK}"
    ${Else}
      !insertmacro IsShortcutTarget "${NEW_LINK}" "$INSTDIR\${MAINBINARYNAME}.exe"
      Pop $0
      ${If} $0 = 1
        Delete "${LINK}"
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Refresh and rename only our own links; never replace unrelated shortcuts.
  ${If} $AppStartMenuFolder != ""
    !insertmacro MedCatRefreshLink "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk" "$SMPROGRAMS\MedCat.lnk"
  ${EndIf}
  !insertmacro MedCatRefreshLink "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$SMPROGRAMS\MedCat.lnk"
  !insertmacro MedCatRefreshLink "$DESKTOP\${PRODUCTNAME}.lnk" "$DESKTOP\MedCat.lnk"
  ${If} $MedCatMoved != ""
    !insertmacro IsShortcutTarget "$SMPROGRAMS\MedCat.lnk" "$MedCatMoved\${MAINBINARYNAME}.exe"
    Pop $0
    ${If} $0 = 1
      !insertmacro MedCatRetargetLink "$SMPROGRAMS\MedCat.lnk"
    ${EndIf}
    !insertmacro IsShortcutTarget "$DESKTOP\MedCat.lnk" "$MedCatMoved\${MAINBINARYNAME}.exe"
    Pop $0
    ${If} $0 = 1
      !insertmacro MedCatRetargetLink "$DESKTOP\MedCat.lnk"
    ${EndIf}
  ${EndIf}
!macroend

!macro MedCatDeleteLink LINK
  !insertmacro IsShortcutTarget "${LINK}" "$INSTDIR\${MAINBINARYNAME}.exe"
  Pop $0
  ${If} $0 = 1
    !insertmacro UnpinShortcut "${LINK}"
    Delete "${LINK}"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    !insertmacro MedCatDeleteLink "$SMPROGRAMS\MedCat.lnk"
    !insertmacro MedCatDeleteLink "$DESKTOP\MedCat.lnk"
  ${EndIf}
!macroend
