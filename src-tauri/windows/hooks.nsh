!include "${TAURIDIR}\windows\upgrade.nsh"

; 服务二进制只能放在管理员保护的安装目录，静默全新安装默认不注册服务。
Var TtgUpgradeNetwork
Var TtgWelcome

!macro NSIS_HOOK_PREINSTALL
  StrCpy $TtgUpgradeNetwork 0
  ReadRegStr $0 HKLM "SYSTEM\CurrentControlSet\Services\TtgNetwork" "ImagePath"
  StrCmp $0 "" ttg_pre_done
  StrCmp $0 '$\"$INSTDIR\ttg-network.exe$\"' 0 ttg_pre_conflict
  StrCmp $INSTDIR "$PROGRAMFILES64\Ttg" 0 ttg_pre_conflict
  ; 上次更新在替换文件时中断，仍可从已校验的默认路径恢复服务。
  IfFileExists "$INSTDIR\ttg-network.exe" 0 ttg_pre_ready
  nsExec::ExecToLog '"$INSTDIR\ttg-network.exe" --stop'
  Pop $1
  StrCmp $1 0 0 ttg_pre_conflict
ttg_pre_ready:
  StrCpy $TtgUpgradeNetwork 1
  Goto ttg_pre_done
ttg_pre_conflict:
  MessageBox MB_ICONSTOP "无法核对或暂停现有 TtgNetwork 服务。请检查服务状态和安装目录后重试。" /SD IDOK
  Abort
ttg_pre_done:
!macroend

!macro NSIS_HOOK_POSTINSTALL
  StrCmp $INSTDIR "$PROGRAMFILES64\Ttg" 0 ttg_other_directory
  StrCmp $TtgUpgradeNetwork 1 ttg_install_network
  ClearErrors
  ${GetOptions} $InstallerArgs "/TtgNetwork" $0
  IfErrors 0 ttg_install_network
  ; 升级保留之前未安装服务的选择。同版本修复时允许重新选择。
  StrCmp $TtgAction "upgrade" ttg_done
  IfSilent ttg_done
  StrCmp $PassiveMode 1 ttg_done
  MessageBox MB_YESNO|MB_ICONQUESTION "是否启用分应用网络统计？$\r$\n$\r$\n将安装并自动启动 TtgNetwork 服务。仅在你开始记录并打开此功能时采集，不保存访问地址和通信内容。$\r$\n$\r$\n选“否”可继续使用时间和整机流量统计。" /SD IDNO IDYES ttg_install_network
  Goto ttg_done
ttg_install_network:
  nsExec::ExecToLog '"$INSTDIR\ttg-network.exe" --install'
  Pop $1
  StrCmp $1 0 ttg_done
  MessageBox MB_ICONEXCLAMATION "网络服务未能启动。Ttg 仍可统计屏幕时间和整机流量，请检查权限后重新运行安装包。" /SD IDOK
  Goto ttg_done
ttg_other_directory:
  StrCmp $TtgAction "upgrade" ttg_done
  MessageBox MB_ICONINFORMATION "仅默认的 Program Files\Ttg 目录支持分应用网络服务。当前安装可使用时间和整机流量统计。" /SD IDOK
ttg_done:
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ReadRegStr $0 HKLM "SYSTEM\CurrentControlSet\Services\TtgNetwork" "ImagePath"
  StrCmp $0 '$\"$INSTDIR\ttg-network.exe$\"' 0 ttg_un_done
  StrCmp $INSTDIR "$PROGRAMFILES64\Ttg" 0 ttg_un_done
  StrCmp $UpdateMode 1 0 ttg_un_delete
  nsExec::ExecToLog '"$INSTDIR\ttg-network.exe" --stop'
  Goto ttg_un_status
ttg_un_delete:
  nsExec::ExecToLog '"$INSTDIR\ttg-network.exe" --remove'
ttg_un_status:
  Pop $1
  StrCmp $1 0 ttg_un_done
  MessageBox MB_ICONSTOP "移除 TtgNetwork 服务失败，已取消卸载以保护现有文件。" /SD IDOK
  Abort
ttg_un_done:
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  StrCmp $UpdateMode 1 ttg_keep_start
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Ttg"
  StrCmp $0 '$\"$INSTDIR\TtgDesktop.exe$\" --background' 0 ttg_keep_start
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Ttg"
ttg_keep_start:
!macroend
