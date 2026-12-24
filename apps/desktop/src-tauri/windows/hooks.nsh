; Takes the webcam out of Windows when NEXUS is uninstalled. An update leaves it alone.
; NEXUS does the work itself, so a copy of it has to outlive the deleting of its files. Windows
; asks for an administrator, and only if the webcam was ever set up on this PC.

!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    InitPluginsDir
    CopyFiles /SILENT "$INSTDIR\${MAINBINARYNAME}.exe" "$PLUGINSDIR\${MAINBINARYNAME}.exe"
  ${EndIf}
!macroend

; At the end, when NEXUS is closed and no longer uses the webcam.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
  ${AndIf} ${FileExists} "$PLUGINSDIR\${MAINBINARYNAME}.exe"
    nexus_webcam_again:
    ClearErrors
    StrCpy $0 1
    ExecWait '"$PLUGINSDIR\${MAINBINARYNAME}.exe" --forget-webcam' $0
    ${If} $0 <> 0
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "The webcam part of NEXUS is still in Windows. Removing it needs the permission of an administrator.$\n$\nIt does nothing without NEXUS. If you cancel, it stays in Program Files\NEXUS." /SD IDCANCEL IDRETRY nexus_webcam_again
    ${EndIf}
  ${EndIf}
!macroend
