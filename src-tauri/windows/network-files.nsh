; 普通用户隔离测试与正式安装器复用相同的文件操作，目标根目录由各自的脚本在编译期固定。
!macro TtgGuardNetworkDir failed
  System::Call 'kernel32::GetFileAttributesW(w "${TTG_NET_DIR}") i .r0'
  IntOp $0 $0 & 0x410
  StrCmp $0 16 0 ${failed}
!macroend

; 始终从包内直接释放管理程序。拒绝目录联接，不能从用户可写的主程序位置复制或执行服务镜像。
!macro TtgExtractNetwork failed
  ClearErrors
  CreateDirectory "${TTG_NET_DIR}"
  IfErrors ${failed}
  !insertmacro TtgGuardNetworkDir ${failed}
  SetOutPath "${TTG_NET_DIR}"
  IfErrors ${failed}
  ; 先移除旧的目录项，防止覆盖硬链接指向的文件。被占用时终止本次安装。
  IfFileExists "${TTG_NET_HELPER}" 0 +2
    Delete "${TTG_NET_HELPER}"
  IfErrors ${failed}
  File "/oname=TtgNetworkSetup.exe" "${TAURIDIR}\..\target\release\ttg-network.exe"
  IfErrors ${failed}
!macroend

; 卸载仅删除属于本产品的两个文件。非空目录和统计数据不递归清理。
!macro TtgRemoveNetworkFiles done failed
  SetOutPath "$TEMP"
  IfFileExists "${TTG_NET_DIR}\*.*" 0 ${done}
  !insertmacro TtgGuardNetworkDir ${failed}
  ClearErrors
  IfFileExists "${TTG_NET_DIR}\ttg-network.exe" 0 +2
    Delete "${TTG_NET_DIR}\ttg-network.exe"
  IfFileExists "${TTG_NET_HELPER}" 0 +2
    Delete "${TTG_NET_HELPER}"
  IfErrors ${failed}
  RMDir "${TTG_NET_DIR}"
  ; 默认安装时同目录内可能仍有主程序，其余文件由主卸载逻辑核对和清理。
  ClearErrors
!macroend
