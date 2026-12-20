; 这些宏只在模板声明完 Tauri 变量后展开。测试包复用同一段决策代码，不写用户注册表。
Var TtgAction
Var TtgInstalledName
Var TtgPublisher
Var TtgBinary
Var TtgLocation
Var TtgUninstall

; 仅接受本产品已发行的稳定版三段版本号。未知格式不能作为更旧版本覆盖。
!macro TtgInstallPolicy
Function TtgClassify
  StrCpy $TtgAction "conflict"
  StrCmp $WixSearchResult "" 0 ttg_classified
  StrCmp "$TtgInstalledName$TtgPublisher$TtgBinary$TtgLocation$TtgUninstall$ExistingVersion" "" 0 ttg_has_record
  StrCpy $TtgAction "fresh"
  Return
ttg_has_record:
  StrCmp $TtgInstalledName "${PRODUCTNAME}" 0 ttg_classified
  StrCmp $TtgPublisher "${MANUFACTURER}" 0 ttg_classified
  StrCmp $TtgBinary "${MAINBINARYNAME}.exe" 0 ttg_classified
  StrCmp $INSTDIR "" ttg_classified
  StrCmp $TtgLocation '$\"$INSTDIR$\"' 0 ttg_classified
  StrCmp $TtgUninstall '$\"$INSTDIR\uninstall.exe$\"' 0 ttg_classified
  ; 与发布脚本一致，只接受 x.y.z，拒绝缺段、多段、前导零及非数字字段。
  StrCpy $1 0
  StrCpy $2 0
  StrCpy $3 ""
  ${Do}
    StrCpy $0 $ExistingVersion 1 $1
    ${If} $0 == "."
    ${OrIf} $0 == ""
      StrCmp $3 "" ttg_classified
      IntFmt $4 "%u" $3
      StrCmp $4 $3 0 ttg_classified
      IntCmpU $4 65535 0 0 ttg_classified
      IntOp $2 $2 + 1
      StrCpy $3 ""
      ${IfThen} $0 == "" ${|} ${Break} ${|}
    ${Else}
      StrCpy $3 "$3$0"
    ${EndIf}
    IntOp $1 $1 + 1
  ${Loop}
  StrCmp $2 3 0 ttg_classified
  nsis_tauri_utils::SemverCompare "${VERSION}" $ExistingVersion
  Pop $VersionCompareResult
  StrCmp $VersionCompareResult "1" 0 +2
    StrCpy $TtgAction "upgrade"
  StrCmp $VersionCompareResult "0" 0 +2
    StrCpy $TtgAction "repair"
  StrCmp $VersionCompareResult "-1" 0 +2
    StrCpy $TtgAction "downgrade"
ttg_classified:
FunctionEnd
!macroend

; 只读取当前位数、安装范围对应的卸载记录。不执行旧版卸载器，保留登录项和服务配置。
!macro TtgMaintenancePages
!insertmacro TtgInstallPolicy
!insertmacro TtgLegacyPolicy
Function TtgDetectExisting
  Call FindWixInstall
  ReadRegStr $TtgInstalledName SHCTX "${UNINSTKEY}" "DisplayName"
  ReadRegStr $TtgPublisher SHCTX "${UNINSTKEY}" "Publisher"
  ReadRegStr $TtgBinary SHCTX "${UNINSTKEY}" "MainBinaryName"
  ReadRegStr $TtgLocation SHCTX "${UNINSTKEY}" "InstallLocation"
  ReadRegStr $TtgUninstall SHCTX "${UNINSTKEY}" "UninstallString"
  ReadRegStr $ExistingVersion SHCTX "${UNINSTKEY}" "DisplayVersion"
  Call TtgClassify
  ${If} $TtgAction == "fresh"
    StrCpy $TtgWelcome "将安装 Ttg ${VERSION}。$\r$\n$\r$\n使用记录和设置保存在当前 Windows 账户下。重新安装会沿用原有数据。"
  ${ElseIf} $TtgAction == "upgrade"
  ${OrIf} $TtgAction == "repair"
    StrCpy $TtgWelcome "当前版本  $ExistingVersion$\r$\n安装版本  ${VERSION}$\r$\n安装目录  $INSTDIR$\r$\n$\r$\n将保留使用记录和设置，无需卸载。请先右键任务栏托盘图标，选择退出 Ttg。"
    StrCpy $NoShortcutMode 1
  ${ElseIf} $TtgAction == "downgrade"
    MessageBox MB_ICONSTOP "已安装的 Ttg $ExistingVersion 更新。旧版可能无法读取现有数据，已取消安装。" /SD IDOK
    Abort
  ${Else}
    MessageBox MB_ICONSTOP "无法核对现有 Ttg 的安装目录、产品信息或版本。请检查安装记录，不要变更原有安装路径。" /SD IDOK
    Abort
  ${EndIf}
  ClearErrors
FunctionEnd

; 升级与修复保持原目录，避免登录项、服务和快捷方式指向已失效的路径。
Function TtgDirectoryPage
  ${IfThen} $TtgAction != "fresh" ${|} Abort ${|}
  Call SkipIfPassive
FunctionEnd
!macroend

; 完成页声明控件后才可引用复选框。覆盖安装时保留用户主动删除快捷方式的选择。
!macro TtgFinishPage
Function TtgFinishShow
  ${If} $TtgAction != "fresh"
    SendMessage $mui.FinishPage.ShowReadme ${BM_SETCHECK} ${BST_UNCHECKED} 0
    ShowWindow $mui.FinishPage.ShowReadme ${SW_HIDE}
  ${EndIf}
FunctionEnd
!macroend

; 让桌面端正常退出并落盘。仅询问 Restart Manager，禁止强制关闭任何进程或会话。
!macro TtgRequireClosed executablePath productName
  ${Do}
    ${IfNot} ${FileExists} "${executablePath}"
      ${Break}
    ${EndIf}
    !insertmacro RestartManager_StartSession $RestartManagerSession
    StrCpy $0 -1
    ${If} $RestartManagerSession != ""
      !insertmacro RestartManager_RegisterFile $RestartManagerSession "${executablePath}"
      ${If} $0 == 0
        System::Call 'RSTRTMGR::RmGetList(i $RestartManagerSession, *i .r1, *i .r2, p 0, *i .r3) i .r0'
      ${EndIf}
      !insertmacro RestartManager_EndSession $RestartManagerSession
    ${EndIf}
    ${If} $0 == 0
      ${Break}
    ${ElseIf} $0 == 234
      StrCpy $0 "${productName} 仍在运行。请右键任务栏托盘图标并选择退出，再点“重试”。仅关闭窗口会继续记录。"
    ${Else}
      StrCpy $0 "无法确认 ${productName} 已退出，请关闭程序后重试。"
    ${EndIf}
    ${If} $PassiveMode != 1
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$0" /SD IDCANCEL IDCANCEL +2
      ${Continue}
    ${EndIf}
    SetErrorLevel 32
    Abort "$0"
  ${Loop}
!macroend
