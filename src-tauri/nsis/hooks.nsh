!macro NSIS_HOOK_POSTINSTALL
  !define _MW_ID "${__LINE__}"
  Push $0

  ; Check 64-bit registry view: HKLM\SOFTWARE\WinFsp
  ClearErrors
  ReadRegStr $0 HKLM64 "SOFTWARE\WinFsp" "InstallDir"
  IfErrors momount_winfsp_chk_reg32_${_MW_ID}
  StrCmp $0 "" momount_winfsp_chk_reg32_${_MW_ID}
  IfFileExists "$0\bin\winfsp-x64.dll" momount_winfsp_already_installed_${_MW_ID}
  IfFileExists "$0bin\winfsp-x64.dll" momount_winfsp_already_installed_${_MW_ID}

  momount_winfsp_chk_reg32_${_MW_ID}:
  ; Check 32-bit registry view: HKLM\SOFTWARE\WinFsp (WOW6432Node)
  ClearErrors
  ReadRegStr $0 HKLM32 "SOFTWARE\WinFsp" "InstallDir"
  IfErrors momount_winfsp_chk_wow64_${_MW_ID}
  StrCmp $0 "" momount_winfsp_chk_wow64_${_MW_ID}
  IfFileExists "$0\bin\winfsp-x64.dll" momount_winfsp_already_installed_${_MW_ID}
  IfFileExists "$0bin\winfsp-x64.dll" momount_winfsp_already_installed_${_MW_ID}

  momount_winfsp_chk_wow64_${_MW_ID}:
  ; Explicit WOW6432Node check
  ClearErrors
  ReadRegStr $0 HKLM64 "SOFTWARE\WOW6432Node\WinFsp" "InstallDir"
  IfErrors momount_winfsp_chk_files_${_MW_ID}
  StrCmp $0 "" momount_winfsp_chk_files_${_MW_ID}
  IfFileExists "$0\bin\winfsp-x64.dll" momount_winfsp_already_installed_${_MW_ID}
  IfFileExists "$0bin\winfsp-x64.dll" momount_winfsp_already_installed_${_MW_ID}

  momount_winfsp_chk_files_${_MW_ID}:
  ; Check standard Program Files directories
  IfFileExists "$PROGRAMFILES32\WinFsp\bin\winfsp-x64.dll" momount_winfsp_already_installed_${_MW_ID}
  IfFileExists "$PROGRAMFILES64\WinFsp\bin\winfsp-x64.dll" momount_winfsp_already_installed_${_MW_ID}

  ; Not installed: run bundled offline WinFsp MSI with UAC elevation
  IfFileExists "$INSTDIR\resources\winfsp.msi" 0 momount_winfsp_done_${_MW_ID}
  DetailPrint "Installing bundled WinFsp driver..."
  ClearErrors
  ExecShellWait "runas" "msiexec.exe" '/i "$INSTDIR\resources\winfsp.msi" /passive /norestart' SW_SHOWNORMAL
  ClearErrors
  Goto momount_winfsp_done_${_MW_ID}

  momount_winfsp_already_installed_${_MW_ID}:
  DetailPrint "WinFsp is already installed; skipping WinFsp installer."

  momount_winfsp_done_${_MW_ID}:
  Pop $0
  !undef _MW_ID
!macroend
