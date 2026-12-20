!include "${TAURIDIR}\windows\upgrade.nsh"
!include "${TAURIDIR}\windows\network-policy.nsh"
!include "${TAURIDIR}\gen\network-pair.nsh"

Var TtgWelcome
!insertmacro TtgNetworkPolicy
!define TTG_NET_DIR "$PROGRAMFILES64\Ttg"
!define TTG_NET_HELPER "${TTG_NET_DIR}\TtgNetworkSetup.exe"
!define TTG_NET_KEY "SYSTEM\CurrentControlSet\Services\TtgNetwork"

; 始终从包内直接释放管理程序。拒绝目录联接，不能从用户可写的主程序位置复制或执行服务镜像。
!macro TtgExtractNetwork failed
  ClearErrors
  CreateDirectory "${TTG_NET_DIR}"
  IfErrors ${failed}
  System::Call 'kernel32::GetFileAttributesW(w "${TTG_NET_DIR}") i .r0'
  IntOp $0 $0 & 0x410
  StrCmp $0 16 0 ${failed}
  SetOutPath "${TTG_NET_DIR}"
  IfErrors ${failed}
  ; 先移除旧的目录项，防止覆盖硬链接指向的文件。被占用时终止本次安装。
  IfFileExists "${TTG_NET_HELPER}" 0 +2
    Delete "${TTG_NET_HELPER}"
  IfErrors ${failed}
  File "/oname=TtgNetworkSetup.exe" "${TAURIDIR}\..\target\release\ttg-network.exe"
  IfErrors ${failed}
!macroend

!macro NSIS_HOOK_PREINSTALL
  ReadRegStr $TtgNetworkImage HKLM "${TTG_NET_KEY}" "ImagePath"
  ReadRegStr $TtgNetworkPrior SHCTX "${UNINSTKEY}" "TtgNetworkSHA256"
  StrCpy $TtgNetworkQuiet $PassiveMode
  IfSilent 0 +2
    StrCpy $TtgNetworkQuiet 1
  StrCpy $TtgNetworkExplicit 0
  ClearErrors
  ${GetOptions} $InstallerArgs "/TtgNetwork" $0
  IfErrors +2
    StrCpy $TtgNetworkExplicit 1
  Call TtgDecideNetwork
  StrCmp $TtgNetworkPlan "conflict" ttg_pre_conflict
  !insertmacro TtgExtractNetwork ttg_pre_conflict
  StrCmp $TtgNetworkPlan "restore" 0 ttg_pre_ready
  nsExec::ExecToLog '"${TTG_NET_HELPER}" --stop'
  Pop $1
  StrCmp $1 0 0 ttg_pre_conflict
ttg_pre_ready:
  SetOutPath $INSTDIR
  Goto ttg_pre_done
ttg_pre_conflict:
  MessageBox MB_ICONSTOP "无法核对网络组件目录或暂停已有 TtgNetwork 服务。请检查服务归属和系统程序目录后重试。" /SD IDOK
  Abort
ttg_pre_done:
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; 两个值都来自已构建的安装包，不读取目标磁盘上的程序生成摘要。
  ClearErrors
  WriteRegStr SHCTX "${UNINSTKEY}" "TtgDesktopSHA256" "${TTG_DESKTOP_SHA256}"
  WriteRegStr SHCTX "${UNINSTKEY}" "TtgNetworkSHA256" "${TTG_NETWORK_SHA256}"
  IfErrors ttg_net_failed
  StrCmp $TtgNetworkPlan "skip" ttg_done
  StrCmp $TtgNetworkPlan "ask" 0 ttg_install_network
  MessageBox MB_YESNO|MB_ICONQUESTION "是否启用分应用网络统计？$\r$\n$\r$\n主程序保留在 $INSTDIR。网络服务将独立安装到 ${TTG_NET_DIR}，随 Windows 启动。仅在已授权的 Ttg 记录期间统计流量，不保存地址和通信正文。$\r$\n$\r$\n选“否”后仍可使用整机统计，稍后可在设置中安装。" /SD IDNO IDYES ttg_install_network
  Goto ttg_done
ttg_install_network:
  SetOutPath "${TTG_NET_DIR}"
  nsExec::ExecToLog '"${TTG_NET_HELPER}" --install'
  Pop $1
  SetOutPath $INSTDIR
  StrCmp $1 0 ttg_done
ttg_net_failed:
  MessageBox MB_ICONEXCLAMATION "分应用服务未就绪。整机流量可继续使用，请打开 Ttg 设置检查并修复网络服务。" /SD IDOK
ttg_done:
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ReadRegStr $0 HKLM "${TTG_NET_KEY}" "ImagePath"
  StrCmp $0 "" ttg_un_files
  StrCmp $0 '$\"${TTG_NET_DIR}\ttg-network.exe$\"' 0 ttg_un_failed
  ; 即使管理程序已丢失，卸载器也能从自身提取可信副本完成清理。
  !insertmacro TtgExtractNetwork ttg_un_failed
  StrCmp $UpdateMode 1 0 ttg_un_delete
  nsExec::ExecToLog '"${TTG_NET_HELPER}" --stop'
  Goto ttg_un_status
ttg_un_delete:
  nsExec::ExecToLog '"${TTG_NET_HELPER}" --remove'
ttg_un_status:
  Pop $1
  StrCmp $1 0 0 ttg_un_failed
ttg_un_files:
  StrCmp $UpdateMode 1 ttg_un_done
  SetOutPath "$TEMP"
  IfFileExists "${TTG_NET_DIR}\*.*" 0 ttg_un_done
  System::Call 'kernel32::GetFileAttributesW(w "${TTG_NET_DIR}") i .r0'
  IntOp $0 $0 & 0x410
  StrCmp $0 16 0 ttg_un_failed
  Delete "${TTG_NET_DIR}\ttg-network.exe"
  Delete "${TTG_NET_HELPER}"
  RMDir "${TTG_NET_DIR}"
  Goto ttg_un_done
ttg_un_failed:
  MessageBox MB_ICONSTOP "无法核对或移除 TtgNetwork。已取消卸载，统计数据和设置保持不变。" /SD IDOK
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
