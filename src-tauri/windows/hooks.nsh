; The VektorMemory service normally runs from vektor.exe itself, so the file is locked
; while the service is up. Stop it before an install or update replaces the file...
!macro NSIS_HOOK_PREINSTALL
  nsExec::Exec '"$SYSDIR\sc.exe" stop VektorMemory'
  Pop $0
  Sleep 2000
!macroend

; ...then let the new version put things back: the service, if it was on, running this
; version from this folder, and the autostart task, if it is in use. The installer is
; already elevated (per-machine), so the exe's admin manifest does not prompt again.
!macro NSIS_HOOK_POSTINSTALL
  nsExec::Exec '"$INSTDIR\${MAINBINARYNAME}.exe" --after-install'
  Pop $0
!macroend

; Remove the service before the files are deleted on uninstall, with the copy it runs
; from when Vektor is not in Program Files (see src/memory/service.rs), and the task
; that would go on trying to open Vektor at every logon.
!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec '"$SYSDIR\sc.exe" stop VektorMemory'
  Pop $0
  Sleep 1500
  nsExec::Exec '"$SYSDIR\sc.exe" delete VektorMemory'
  Pop $0
  Delete /REBOOTOK "$PROGRAMFILES64\VektorMemory\VektorMemory.exe"
  RMDir "$PROGRAMFILES64\VektorMemory"
  nsExec::Exec '"$SYSDIR\schtasks.exe" /Delete /TN Vektor /F'
  Pop $0
!macroend
