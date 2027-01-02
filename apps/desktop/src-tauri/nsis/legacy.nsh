; The app was called Kivori until the rename to Solmarin. To Windows that is another product, with
; its own folder, uninstall entry and shortcuts, so installing Solmarin replaces it here: no second
; app and no dead shortcut. Kivori's settings folder (id.cunilab.kivori) is not touched; the app
; copies it on first start, and moves the autostart entry then, so that an entry switched off in
; Windows stays switched off.
;
; Kivori's own uninstaller is not run: it would delete the autostart entry before the app saw it.
; Its uninstall entry and uninstall.exe go only once the program is really gone, so that a later
; install finds what is left and tries again.

!define OLD_PRODUCT "Kivori"
!define OLD_BINARY "kivori-desktop.exe"
!define OLD_UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${OLD_PRODUCT}"
; A locked file is tried this often, half a second apart.
!define OLD_TRIES 10

; Install folders are stored in quotes by the uninstall entry, without by the product's own key.
!macro UNQUOTE VALUE
  StrCpy $R8 ${VALUE} 1
  ${If} $R8 == '"'
    StrCpy ${VALUE} ${VALUE} -1 1
  ${EndIf}
!macroend

; Takes $R9 as the answer if it holds Kivori's program and nothing before it did.
!macro TRY_EARLIER_FOLDER
  ${If} $R7 == ""
  ${AndIf} $R9 != ""
  ${AndIf} ${FileExists} "$R9\${OLD_BINARY}"
    StrCpy $R7 $R9
  ${EndIf}
!macroend

; Leaves Kivori's install folder in $R9, or "" without one. Uses $R7 and $R8. A half-removed Kivori
; has no uninstall entry any more, so the other places that name its folder are asked too.
!macro READ_EARLIER_FOLDER
  StrCpy $R7 ""
  ReadRegStr $R9 HKCU "${OLD_UNINSTKEY}" "InstallLocation"
  !insertmacro UNQUOTE $R9
  !insertmacro TRY_EARLIER_FOLDER
  ReadRegStr $R9 HKCU "Software\cunilab\${OLD_PRODUCT}" ""
  !insertmacro TRY_EARLIER_FOLDER
  ReadRegStr $R9 HKCU "Software\immer\${OLD_PRODUCT}" ""
  !insertmacro TRY_EARLIER_FOLDER
  StrCpy $R9 "$LOCALAPPDATA\${OLD_PRODUCT}"
  !insertmacro TRY_EARLIER_FOLDER
  ${If} $R7 == ""
    ; No program left: what the uninstall entry names is still tidied.
    ReadRegStr $R7 HKCU "${OLD_UNINSTKEY}" "InstallLocation"
    !insertmacro UNQUOTE $R7
  ${EndIf}
  StrCpy $R9 $R7
!macroend

; An update keeps to the place the person chose for Kivori: the same parent, under the new name.
; Only for the first Solmarin, and only into a folder that is not there yet.
!macro KEEP_EARLIER_PLACE
  ${If} $UpdateMode = 1
  ${AndIf} $R9 != ""
  ${AndIf} $R9 != "$LOCALAPPDATA\${OLD_PRODUCT}"
  ${AndIf} $INSTDIR == "$LOCALAPPDATA\${PRODUCTNAME}"
    ReadRegStr $R8 SHCTX "${MANUPRODUCTKEY}" ""
    ${If} $R8 == ""
      ${GetParent} $R9 $R8
      ${If} $R8 != ""
      ${AndIfNot} ${FileExists} "$R8\${PRODUCTNAME}\*.*"
        ClearErrors
        CreateDirectory "$R8\${PRODUCTNAME}"
        ${IfNot} ${Errors}
          ; The section already stands in the default folder: move over, then drop it if empty.
          SetOutPath "$R8\${PRODUCTNAME}"
          RMDir "$INSTDIR"
          StrCpy $INSTDIR "$R8\${PRODUCTNAME}"
        ${EndIf}
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

; Before any file is written: Kivori must not be running beside the new app.
!macro STOP_EARLIER_APP
  Push $R7
  Push $R8
  Push $R9
  !insertmacro READ_EARLIER_FOLDER
  ${If} $R9 != ""
    !insertmacro CheckIfAppIsRunning "$R9\${OLD_BINARY}" "${OLD_PRODUCT}"
    !insertmacro KEEP_EARLIER_PLACE
  ${EndIf}
  Pop $R9
  Pop $R8
  Pop $R7
!macroend

; Removes what Kivori installed in $R9, and nothing else: other files there are the person's. Sets
; $R6 when the program could not be removed.
;
; The new app in $R9 means it is its own folder, however the two are spelled (a junction, a subst
; drive): the uninstaller and notices there are the new app's.
!macro REMOVE_EARLIER_FILES
  StrCpy $R8 0
  ${Do}
    Delete "$R9\${OLD_BINARY}"
    Delete "$R9\espflash.exe" ; shipped beside the app up to 0.3.1
    ${IfNot} ${FileExists} "$R9\${OLD_BINARY}"
    ${AndIfNot} ${FileExists} "$R9\espflash.exe"
      ${ExitDo}
    ${EndIf}
    IntOp $R8 $R8 + 1
    ${If} $R8 >= ${OLD_TRIES}
      ${ExitDo}
    ${EndIf}
    Sleep 500
  ${Loop}
  ${If} ${FileExists} "$R9\${MAINBINARYNAME}.exe"
    ; Kivori's entry would remove the new app. A program left here is still found by its own key.
    DeleteRegKey HKCU "${OLD_UNINSTKEY}"
  ${EndIf}
  ${If} ${FileExists} "$R9\${OLD_BINARY}"
    StrCpy $R6 "left"
  ${ElseIfNot} ${FileExists} "$R9\${MAINBINARYNAME}.exe"
    Delete "$R9\uninstall.exe"
    Delete "$R9\THIRD_PARTY_NOTICES.md"
    ; A process of the old app may still stand in the folder for a moment.
    StrCpy $R8 0
    ${Do}
      ClearErrors
      RMDir "$R9"
      ${IfNot} ${Errors}
        ${ExitDo}
      ${EndIf}
      IntOp $R8 $R8 + 1
      ${If} $R8 >= 4
        ${ExitDo}
      ${EndIf}
      Sleep 500
    ${Loop}
  ${EndIf}
!macroend

; A shortcut Kivori had gets one of the new app in its place. An update creates none by itself.
; The old one is unpinned first, or a pinned icon would stay behind and lead nowhere.
!macro REPLACE_EARLIER_SHORTCUT FOLDER
  ${If} ${FileExists} "${FOLDER}\${OLD_PRODUCT}.lnk"
    Push $0
    Push $1
    !insertmacro UnpinShortcut "${FOLDER}\${OLD_PRODUCT}.lnk"
    Pop $1
    Pop $0
    Delete "${FOLDER}\${OLD_PRODUCT}.lnk"
    CreateShortcut "${FOLDER}\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    !insertmacro SetLnkAppUserModelId "${FOLDER}\${PRODUCTNAME}.lnk"
  ${EndIf}
!macroend

; After the new app is in place, so that a failed install leaves Kivori working.
!macro REPLACE_EARLIER_APP
  Push $R6
  Push $R7
  Push $R8
  Push $R9
  StrCpy $R6 ""
  !insertmacro READ_EARLIER_FOLDER
  ${If} $R9 != ""
    !insertmacro REMOVE_EARLIER_FILES
  ${EndIf}
  !insertmacro REPLACE_EARLIER_SHORTCUT "$DESKTOP"
  !insertmacro REPLACE_EARLIER_SHORTCUT "$SMPROGRAMS"
  ${If} $R6 == ""
    DeleteRegKey HKCU "${OLD_UNINSTKEY}"
    DeleteRegKey HKCU "Software\cunilab\${OLD_PRODUCT}"
    DeleteRegKey HKCU "Software\immer\${OLD_PRODUCT}"
    DeleteRegKey /ifempty HKCU "Software\immer"
  ${EndIf}
  Pop $R9
  Pop $R8
  Pop $R7
  Pop $R6
!macroend

; NSIS's RMDir /r walks into a junction and empties what it points at; Windows' rd removes the
; junction itself. Uses $R8.
!macro REMOVE_TREE_KEEPING_LINK_TARGETS FOLDER
  ${If} ${FileExists} "${FOLDER}\*.*"
    nsExec::Exec '"$SYSDIR\cmd.exe" /c rd /s /q "${FOLDER}"'
    Pop $R8
  ${EndIf}
!macroend

; "Delete app data" means the settings under the old names too, or the next install would bring
; them back. Never during an update, and not while a Kivori that uses them is still installed.
!macro REMOVE_EARLIER_APP_DATA
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    Push $R7
    Push $R8
    Push $R9
    !insertmacro READ_EARLIER_FOLDER
    ${IfNot} ${FileExists} "$R9\${OLD_BINARY}"
      SetShellVarContext current
      !insertmacro REMOVE_TREE_KEEPING_LINK_TARGETS "$APPDATA\id.cunilab.kivori"
      !insertmacro REMOVE_TREE_KEEPING_LINK_TARGETS "$LOCALAPPDATA\id.cunilab.kivori"
      !insertmacro REMOVE_TREE_KEEPING_LINK_TARGETS "$APPDATA\id.immer.kivori"
      !insertmacro REMOVE_TREE_KEEPING_LINK_TARGETS "$LOCALAPPDATA\id.immer.kivori"
    ${EndIf}
    Pop $R9
    Pop $R8
    Pop $R7
  ${EndIf}
!macroend

; Left over if the app never started after an update.
!macro REMOVE_EARLIER_AUTOSTART
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${OLD_PRODUCT}"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "${OLD_PRODUCT}"
!macroend
