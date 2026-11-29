!include "LogicLib.nsh"
!include "WinMessages.nsh"
!include "x64.nsh"
!define MUI_FINISHPAGE_RUN_NOTCHECKED
!define DOCKSLATE_INSTALLER_KEY "Software\DockSlate\Installer"
!define DOCKSLATE_PATH_SCRIPT_SOURCE "${__FILEDIR__}\user-path.ps1"
!define MUI_CUSTOMFUNCTION_GUIINIT DockSlateRestoreInstallLocation
!define MUI_CUSTOMFUNCTION_UNGUIINIT un.DockSlateRemovalMode

Function DockSlateRestoreInstallLocation
  Push $0
  Push $1
  ReadRegStr $0 HKCU "Software\DockSlate\DockSlate" ""
  ${If} $0 == ""
    ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\DockSlate" "InstallLocation"
    StrCpy $1 $0 1
    ${If} $1 == '$\"'
      StrCpy $1 $0 1 -1
      ${If} $1 != '$\"'
        Goto restore_install_location_done
      ${EndIf}
      StrCpy $0 $0 -1 1
    ${EndIf}
    ${If} $0 == ""
      Goto restore_install_location_done
    ${EndIf}
    GetFullPathName $1 $0
    ${If} $1 != $0
      Goto restore_install_location_done
    ${EndIf}
    ReadRegStr $1 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\DockSlate" "UninstallString"
    ${If} $1 == '$\"$0\uninstall.exe$\"'
      IfFileExists "$0\uninstall.exe" 0 restore_install_location_done
      IfFileExists "$0\dockslate.exe" 0 restore_install_location_done
      ClearErrors
      WriteRegStr HKCU "Software\DockSlate\DockSlate" "" $0
      ${IfNot} ${Errors}
      ${AndIf} $INSTDIR == "$LOCALAPPDATA\DockSlate"
        StrCpy $INSTDIR $0
      ${EndIf}
    ${EndIf}
  ${EndIf}
restore_install_location_done:
  Pop $1
  Pop $0
  System::Call 'kernel32::SetEnvironmentVariableW(w "DOCKSLATE_SETUP_MAINTENANCE", w "1")'
FunctionEnd

Var DockSlatePathMode
Var DockSlatePathExit
Var DockSlateWslExecutable
Var DockSlateWslStatus
Var DockSlateWslMessage
Var DockSlateSetupResult
Var DockSlateRemovalInteractive

!macro DockSlateRemovalFunctions
Function un.DockSlateRemovalMode
  ReadEnvStr $0 "DOCKSLATE_SETUP_MAINTENANCE"
  ${If} $0 == "1"
    StrCpy $UpdateMode 1
  ${EndIf}
  StrCpy $DeleteAppDataCheckboxState 0
  ${If} $UpdateMode == 1
    StrCpy $PassiveMode 1
    Return
  ${EndIf}
  ${If} $PassiveMode == 1
    SetErrorLevel 2
    Quit
  ${EndIf}
  ${If} $PassiveMode <> 1
    IfSilent removal_mode_done
    StrCpy $DockSlateRemovalInteractive 1
    StrCpy $PassiveMode 1
  ${EndIf}
removal_mode_done:
FunctionEnd
!macroend

Function DockSlateReadWslStatus
  Push $0
  Push $1
  StrCpy $DockSlateWslStatus "missing"
  IfFileExists "$DockSlateWslExecutable" 0 wsl_status_done
  nsExec::ExecToStack /TIMEOUT=30000 '"$DockSlateWslExecutable" --status'
  Pop $0
  Pop $1
  StrCpy $DockSlateWslStatus $0
wsl_status_done:
  Pop $1
  Pop $0
FunctionEnd

Function DockSlateRequireWsl
  StrCpy $DockSlateWslExecutable "$SYSDIR\wsl.exe"
  ${If} ${RunningX64}
    StrCpy $DockSlateWslExecutable "$WINDIR\Sysnative\wsl.exe"
  ${EndIf}
  Call DockSlateReadWslStatus
  ${If} $DockSlateWslStatus == "0"
    DetailPrint "Microsoft WSL status check passed. The app verifies WSL 2 and prepares its Docker Engine during installation."
    ClearErrors
    Return
  ${EndIf}
  StrCpy $DockSlateWslMessage "DockSlate needs WSL 2 to run Docker Engine. WSL is missing or its status check failed.$\r$\n$\r$\nChoose OK to authorize Microsoft's WSL installation:$\r$\nwsl --install --no-distribution$\r$\n$\r$\nThis can enable Windows virtualization features and download Microsoft WSL. Internet access and administrator approval (UAC) are required. Windows may require a restart. No general-purpose Linux distribution will be installed, and existing distributions and Docker data will be preserved.$\r$\n$\r$\nCancel stops DockSlate installation."
  ${If} $LANGUAGE = 1042
    StrCpy $DockSlateWslMessage "DockSlate에서 Docker Engine을 실행하려면 WSL 2가 필요합니다. WSL이 없거나 준비 상태를 확인하지 못했습니다.$\r$\n$\r$\n확인을 누르면 Microsoft의 다음 WSL 설치를 승인합니다.$\r$\nwsl --install --no-distribution$\r$\n$\r$\nWindows 가상화 기능을 활성화하고 Microsoft WSL을 다운로드할 수 있습니다. 인터넷 연결과 관리자 권한 승인(UAC)이 필요하며 Windows 재시작이 필요할 수 있습니다. 일반 Linux 배포판은 설치하지 않으며 기존 배포판과 Docker 데이터는 보존합니다.$\r$\n$\r$\n취소를 누르면 DockSlate 설치를 중단합니다."
  ${EndIf}
  MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION|MB_DEFBUTTON2 "$DockSlateWslMessage" /SD IDCANCEL IDOK wsl_install_approved
  StrCpy $DockSlateWslMessage "WSL installation was not approved. DockSlate installation was stopped without enabling WSL or creating its Docker Engine."
  ${If} $LANGUAGE = 1042
    StrCpy $DockSlateWslMessage "WSL 설치를 승인하지 않아 DockSlate 설치를 중단했습니다. WSL 기능 활성화나 DockSlate Docker Engine 생성은 수행하지 않았습니다."
  ${EndIf}
  SetErrorLevel 2
  Abort "$DockSlateWslMessage"
wsl_install_approved:
  IfFileExists "$DockSlateWslExecutable" wsl_install_launch
  StrCpy $DockSlateWslMessage "The Windows system wsl.exe is unavailable, so Microsoft's WSL install command cannot be launched. Repair or install WSL using https://learn.microsoft.com/windows/wsl/install, then run DockSlate Setup again. DockSlate installation was stopped."
  ${If} $LANGUAGE = 1042
    StrCpy $DockSlateWslMessage "Windows 시스템의 wsl.exe를 찾을 수 없어 Microsoft WSL 설치 명령을 실행할 수 없습니다. https://learn.microsoft.com/windows/wsl/install 안내에 따라 WSL을 설치하거나 복구한 뒤 DockSlate 설치를 다시 실행하세요. DockSlate 설치를 중단했습니다."
  ${EndIf}
  MessageBox MB_OK|MB_ICONSTOP "$DockSlateWslMessage" /SD IDOK
  SetErrorLevel 2
  Abort "$DockSlateWslMessage"
wsl_install_launch:
  DetailPrint "Starting explicitly approved Microsoft WSL installation with administrator approval. No Linux distribution is requested."
  ClearErrors
  ExecShellWait "runas" "$DockSlateWslExecutable" "--install --no-distribution" SW_SHOWNORMAL
  ${If} ${Errors}
    StrCpy $DockSlateWslMessage "Administrator approval was declined, or Microsoft WSL installation could not be started. DockSlate installation was stopped."
    ${If} $LANGUAGE = 1042
      StrCpy $DockSlateWslMessage "관리자 승인이 거절되었거나 Microsoft WSL 설치를 시작하지 못했습니다. DockSlate 설치를 중단했습니다."
    ${EndIf}
    MessageBox MB_OK|MB_ICONSTOP "$DockSlateWslMessage" /SD IDOK
    SetErrorLevel 2
    Abort "$DockSlateWslMessage"
  ${EndIf}
  Call DockSlateReadWslStatus
  ${If} $DockSlateWslStatus != "0"
    StrCpy $DockSlateWslMessage "Microsoft WSL installation returned, but WSL is not ready. If Windows requested a restart, save your work and restart Windows, then run DockSlate Setup again. If it still fails, review the Microsoft WSL installer output. DockSlate has not created a Docker Engine or containers. No automatic restart was requested by DockSlate."
    ${If} $LANGUAGE = 1042
      StrCpy $DockSlateWslMessage "Microsoft WSL 설치가 종료되었지만 WSL 준비 상태를 확인하지 못했습니다. Windows에서 재시작을 안내했다면 작업을 저장하고 Windows를 다시 시작한 뒤 DockSlate 설치를 재실행하세요. 계속 실패하면 Microsoft WSL 설치창의 오류를 확인하세요. DockSlate Docker Engine이나 컨테이너는 생성하지 않았으며 자동 재부팅을 요청하지 않았습니다."
    ${EndIf}
    MessageBox MB_OK|MB_ICONEXCLAMATION "$DockSlateWslMessage" /SD IDOK
    SetErrorLevel 2
    Abort "$DockSlateWslMessage"
  ${EndIf}
  DetailPrint "Microsoft WSL status check passed after the approved installation."
  ClearErrors
FunctionEnd

!macro DockSlatePathFunctions PREFIX
Function ${PREFIX}DockSlateUpdateUserPath
  Push $0
  Push $1
  Push $2
  StrCpy $DockSlatePathExit 1
  InitPluginsDir
  ClearErrors
  File "/oname=$PLUGINSDIR\dockslate-user-path.ps1" "${DOCKSLATE_PATH_SCRIPT_SOURCE}"
  ${If} ${Errors}
    Goto path_update_done
  ${EndIf}
  System::Call 'kernel32::SetEnvironmentVariableW(w "DOCKSLATE_PATH_SCRIPT", w "$PLUGINSDIR\dockslate-user-path.ps1")'
  System::Call 'kernel32::SetEnvironmentVariableW(w "DOCKSLATE_PATH_MODE", w "$DockSlatePathMode")'
  System::Call 'kernel32::SetEnvironmentVariableW(w "DOCKSLATE_PATH_BIN", w "$INSTDIR\bin")'
  StrCpy $0 "$SYSDIR\WindowsPowerShell\v1.0\powershell.exe"
  ${If} ${RunningX64}
    StrCpy $0 "$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe"
  ${EndIf}
  ${If} $LANGUAGE = 1042
    DetailPrint "Windows 명령·자동 시작 등록 처리 중 ($DockSlatePathMode)..."
  ${Else}
    DetailPrint "Processing Windows command and startup registration ($DockSlatePathMode)..."
  ${EndIf}
  System::Call 'kernel32::GetTickCount() i.r2'
  nsExec::ExecToStack /TIMEOUT=30000 `"$0" -NoLogo -NoProfile -NonInteractive -Command "& ([scriptblock]::Create([IO.File]::ReadAllText($$env:DOCKSLATE_PATH_SCRIPT)))"`
  Pop $DockSlatePathExit
  Pop $1
  System::Call 'kernel32::GetTickCount() i.r0'
  IntOp $0 $0 - $2
  ${If} $LANGUAGE = 1042
    DetailPrint "Windows 등록 처리 결과: $DockSlatePathExit ($0 ms)"
  ${Else}
    DetailPrint "Windows registration result: $DockSlatePathExit ($0 ms)"
  ${EndIf}
  ${If} $DockSlatePathExit != "0"
    DetailPrint "Windows PATH operation failed: $1"
  ${EndIf}
  System::Call 'kernel32::SetEnvironmentVariableW(w "DOCKSLATE_PATH_SCRIPT", p 0)'
  System::Call 'kernel32::SetEnvironmentVariableW(w "DOCKSLATE_PATH_MODE", p 0)'
  System::Call 'kernel32::SetEnvironmentVariableW(w "DOCKSLATE_PATH_BIN", p 0)'
path_update_done:
  Pop $2
  Pop $1
  Pop $0
FunctionEnd
!macroend

!insertmacro DockSlatePathFunctions ""
!insertmacro DockSlatePathFunctions "un."

!macro DockSlateEnvironmentFunctions PREFIX
Function ${PREFIX}DockSlateNotifyEnvironment
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  ${If} $LANGUAGE = 1042
    DetailPrint "Windows 명령 변경을 알리는 중..."
  ${Else}
    DetailPrint "Notifying Windows of command changes..."
  ${EndIf}
  System::Call 'kernel32::GetTickCount() i.r1'
  FindWindow $4 "Progman" ""
  ${If} $4 <> 0
    System::Call 'user32::SendMessageTimeoutW(p r4, i ${WM_SETTINGCHANGE}, p 0, w "Environment", i 0x22, i 750, *p .r5) p.r5'
  ${EndIf}
  System::Call 'user32::GetTopWindow(p 0) p.r0'
notify_next:
  StrCmp $0 0 notify_done
  System::Call 'kernel32::GetTickCount() i.r2'
  IntOp $2 $2 - $1
  IntCmp $2 2000 notify_timeout 0 notify_timeout
  System::Call 'user32::GetWindow(p r0, i 2) p.r3'
  ${If} $0 <> $4
    IntOp $2 2000 - $2
    ${If} $2 > 100
      StrCpy $2 100
    ${EndIf}
    System::Call 'user32::SendMessageTimeoutW(p r0, i ${WM_SETTINGCHANGE}, p 0, w "Environment", i 0x22, i r2, *p .r5) p.r5'
  ${EndIf}
  StrCpy $0 $3
  Goto notify_next
notify_timeout:
  ${If} $LANGUAGE = 1042
    DetailPrint "응답이 느린 프로그램의 알림 대기를 생략했습니다. 필요하면 해당 프로그램을 다시 여세요."
  ${Else}
    DetailPrint "Skipped waiting for slow programs. Reopen those programs if needed."
  ${EndIf}
notify_done:
  ${If} $LANGUAGE = 1042
    DetailPrint "Windows 변경 알림 대기를 마쳤습니다."
  ${Else}
    DetailPrint "Finished waiting for Windows change notifications."
  ${EndIf}
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd
!macroend

!insertmacro DockSlateEnvironmentFunctions ""
!insertmacro DockSlateEnvironmentFunctions "un."

!macro NSIS_HOOK_PREINSTALL
  IfSilent setup_silent_unsupported setup_interactive
setup_silent_unsupported:
  SetErrorLevel 2
  Abort "Interactive setup is required to review and approve Docker Engine installation or startup. No engine changes were approved."
setup_interactive:
  StrCpy $DockSlatePathMode "check"
  Call DockSlateUpdateUserPath
  ${If} $DockSlatePathExit != "0"
    SetErrorLevel 2
    ${If} $LANGUAGE = 1042
      Abort "사용자 PATH를 확인할 수 없어 설치를 중단했습니다. 기존 PATH와 엔진 데이터는 보존했습니다."
    ${EndIf}
    Abort "The current user's PATH could not be checked. Existing PATH entries and engine data were preserved."
  ${EndIf}
  Call DockSlateRequireWsl
!macroend

!macro NSIS_HOOK_POSTINSTALL
  System::Call 'kernel32::SetEnvironmentVariableW(w "DOCKSLATE_SETUP_MAINTENANCE", p 0)'
  StrCpy $DockSlatePathMode "install"
  Call DockSlateUpdateUserPath
  ${If} $DockSlatePathExit != "0"
    SetErrorLevel 2
    ${If} $LANGUAGE = 1042
      Abort "Windows docker 명령 등록을 완료하지 못했습니다. 설치 상세 내역의 PATH 오류를 확인하세요. 기존 엔진 데이터는 보존했습니다."
    ${EndIf}
    Abort "Windows docker command registration is incomplete. Review the PATH error in the installation details. Existing engine data was preserved."
  ${EndIf}
  Call DockSlateNotifyEnvironment
  DetailPrint "Verified the DockSlate bin folder in this user's PATH. Open a new terminal to use docker."
  IfFileExists "$INSTDIR\dockslate.exe" 0 setup_files_missing
  IfFileExists "$INSTDIR\bin\docker.exe" 0 setup_files_missing
  DetailPrint "Preparing Docker Engine, Docker CLI, Compose and Buildx. Review the target and approve installation or startup in the setup window."
  SetOutPath "$INSTDIR"
  ClearErrors
  ExecWait '"$INSTDIR\dockslate.exe" --installer-setup' $DockSlateSetupResult
  ${If} ${Errors}
    StrCpy $DockSlateSetupResult 1
  ${EndIf}
  ${If} $DockSlateSetupResult <> 0
    SetErrorLevel 2
    ${If} $LANGUAGE = 1042
      Abort "Docker Engine 준비를 취소했거나 엔진·Windows docker 명령 검증을 완료하지 못했습니다. 준비창의 오류와 PATH 충돌 여부를 확인하세요. 앱 파일과 기존 엔진 데이터는 보존했습니다. DockSlate 설치를 다시 실행하여 완료하세요."
    ${EndIf}
    Abort "Setup was cancelled, or Docker Engine and the Windows docker command could not be verified. Review the setup error and any PATH conflict. Application files and existing engine data are preserved. Run DockSlate Setup again to finish."
  ${EndIf}
  DetailPrint "Docker Engine, the new-terminal docker command, Compose and Buildx were verified. Open a new terminal to use docker."
  Goto setup_complete
setup_files_missing:
  SetErrorLevel 2
  ${If} $LANGUAGE = 1042
    Abort "설치한 앱 또는 Windows Docker CLI 파일이 없습니다. 엔진 준비는 시작하지 않았습니다."
  ${EndIf}
  Abort "The installed app or Windows Docker CLI is missing. Docker Engine setup was not started."
setup_complete:
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    ${If} $DockSlateRemovalInteractive <> 1
      SetErrorLevel 2
      Quit
    ${EndIf}
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
    StrCpy $0 "en"
    ${If} $LANGUAGE = 1042
      StrCpy $0 "ko"
    ${EndIf}
    ClearErrors
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --installer-uninstall $0' $DockSlateSetupResult
    ${If} ${Errors}
      StrCpy $DockSlateSetupResult 1
      ${If} $LANGUAGE = 1042
        MessageBox MB_OK|MB_ICONSTOP "완전 삭제를 시작하지 못했습니다. 앱 파일과 엔진 데이터는 유지했습니다."
      ${Else}
        MessageBox MB_OK|MB_ICONSTOP "DockSlate removal could not be started. Application files and engine data were preserved."
      ${EndIf}
    ${EndIf}
    ${If} $DockSlateSetupResult <> 0
      SetErrorLevel 2
      Quit
    ${EndIf}
    StrCpy $DeleteAppDataCheckboxState 1
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    StrCpy $DockSlatePathMode "uninstall"
    Call un.DockSlateUpdateUserPath
    ${If} $DockSlatePathExit == "0"
      DeleteRegKey /ifempty HKCU "${DOCKSLATE_INSTALLER_KEY}"
      Call un.DockSlateNotifyEnvironment
    ${Else}
      DetailPrint "The owned PATH entry could not be removed. Other entries were preserved."
    ${EndIf}
    DetailPrint "Verified DockSlate WSL registration and owned engine data were removed."
  ${Else}
    DetailPrint "Update: DockSlate WSL, engine data, settings and startup registration were preserved."
  ${EndIf}
!macroend
