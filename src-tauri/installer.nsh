; 撮影役のタスクを登録・削除する（src/elevate.rs）
!macro NSIS_HOOK_POSTINSTALL
  nsExec::ExecToLog '"$INSTDIR\bpsr-wardrobe.exe" --register'
  Pop $0
!macroend
!macro NSIS_HOOK_PREUNINSTALL
  nsExec::ExecToLog '"$SYSDIR\schtasks.exe" /delete /tn "BPSR Wardrobe Capture" /f'
  Pop $0
!macroend
