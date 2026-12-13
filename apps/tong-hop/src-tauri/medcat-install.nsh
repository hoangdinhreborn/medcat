; Keep Tauri's legacy PRODUCTNAME for locating and replacing existing installations.
; Only change presentation, not the uninstall key, app ID, or program path.
Caption "MedCat Setup"
UninstallCaption "MedCat Uninstall"
!define MUI_WELCOMEPAGE_TITLE "Cài đặt MedCat"

!macro MedCatMigrateStartLink LEGACY_LINK
  !insertmacro IsShortcutTarget "${LEGACY_LINK}" "$INSTDIR\${MAINBINARYNAME}.exe"
  Pop $0
  ${If} $0 = 1
    ${IfNot} ${FileExists} "$SMPROGRAMS\MedCat.lnk"
      Rename "${LEGACY_LINK}" "$SMPROGRAMS\MedCat.lnk"
    ${Else}
      !insertmacro IsShortcutTarget "$SMPROGRAMS\MedCat.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
      Pop $0
      ${If} $0 = 1
        Delete "${LEGACY_LINK}"
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr SHCTX "${UNINSTKEY}" "DisplayName" "MedCat"
  Push $0
  ${If} $AppStartMenuFolder != ""
    !insertmacro MedCatMigrateStartLink "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk"
  ${EndIf}
  !insertmacro MedCatMigrateStartLink "$SMPROGRAMS\${PRODUCTNAME}.lnk"
  Pop $0
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    Push $0
    !insertmacro IsShortcutTarget "$SMPROGRAMS\MedCat.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $0
    ${If} $0 = 1
      !insertmacro UnpinShortcut "$SMPROGRAMS\MedCat.lnk"
      Delete "$SMPROGRAMS\MedCat.lnk"
    ${EndIf}
    Pop $0
  ${EndIf}
!macroend
