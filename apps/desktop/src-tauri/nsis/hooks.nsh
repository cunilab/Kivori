; Tauri NSIS installer hooks (bundle.windows.nsis.installerHooks).
;
; Launch at login (M3 S4) writes HKCU\...\Run\Solmarin through tauri-plugin-autostart (auto-launch:
; the value name is the app's productName, "Solmarin"). The installer is per-user (installMode
; currentUser), so HKCU is the right hive. Without the uninstall hook an uninstall would leave a Run
; entry that points at a deleted exe. The second key is where Windows records the Startup-apps toggle.
;
; legacy.nsh replaces an installed Kivori. The publisher was "immer" until 2026-10-30, and its
; record under HKCU\Software\immer is stale: it is removed with Kivori (and the key if now empty).
!include "${__FILEDIR__}\legacy.nsh"

!macro NSIS_HOOK_PREINSTALL
  !insertmacro STOP_EARLIER_APP
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro REPLACE_EARLIER_APP
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Solmarin"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "Solmarin"
    !insertmacro REMOVE_EARLIER_AUTOSTART
    DeleteRegKey HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"
  ${EndIf}
  !insertmacro REMOVE_EARLIER_APP_DATA
  DeleteRegKey HKCU "Software\immer\Kivori"
  DeleteRegKey /ifempty HKCU "Software\immer"
!macroend
