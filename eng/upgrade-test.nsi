; 无安装动作的普通用户验收程序。只用内存模拟卸载记录，用自己的进程验证文件占用。
Unicode true
RequestExecutionLevel user
SilentInstall silent
AutoCloseWindow true
Name "Ttg 升级规则验收"
OutFile "${CHECKDIR}\TtgUpgradeTest.exe"
!addplugindir "${PLUGINPATH}"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "Win\RestartManager.nsh"
!include "..\src-tauri\windows\upgrade.nsh"
!include "..\src-tauri\windows\network-policy.nsh"
; 文件分离与卸载测试只在本轮新建的校验目录中运行，绝不调用提取的组件。
!define TAURIDIR "..\src-tauri"
!define TTG_NET_DIR "$EXEDIR\模拟系统目录\Ttg"
!define TTG_NET_HELPER "${TTG_NET_DIR}\TtgNetworkSetup.exe"
!include "..\src-tauri\windows\network-files.nsh"

!define PRODUCTNAME "Ttg"
!define MAINBINARYNAME "TtgDesktop"
!define MANUFACTURER "Ttg"
Var ExistingVersion
Var VersionCompareResult
Var WixSearchResult
Var PassiveMode
Var RestartManagerSession
!insertmacro TtgInstallPolicy
!insertmacro TtgNetworkPolicy
!insertmacro TtgLegacyPolicy

; 只比对准备清理的目录，不调用助手，也不访问真实注册表。
!macro CheckLegacy expected code
  Call TtgDecideLegacy
  ${If} $TtgLegacyLocation != "${expected}"
    SetErrorLevel ${code}
    Quit
  ${EndIf}
!macroend

; 只执行网络安装决策，不写机器记录、不调用任何服务程序。
!macro CheckNetwork expected code
  Call TtgDecideNetwork
  ${If} $TtgNetworkPlan != "${expected}"
    SetErrorLevel ${code}
    Quit
  ${EndIf}
!macroend

; 失败时用场景编号返回，调用方无需查看界面或写入日志。
!macro CheckAction expected code
  Call TtgClassify
  ${If} $TtgAction != "${expected}"
    SetErrorLevel ${code}
    Quit
  ${EndIf}
!macroend
; 模拟 Tauri 按实际格式保存的带引号的安装路径及卸载命令。
!macro Installed dir version
  StrCpy $INSTDIR "${dir}"
  StrCpy $TtgInstalledName "Ttg"
  StrCpy $TtgPublisher "Ttg"
  StrCpy $TtgBinary "TtgDesktop.exe"
  StrCpy $TtgLocation '$\"$INSTDIR$\"'
  StrCpy $TtgUninstall '$\"$INSTDIR\uninstall.exe$\"'
  StrCpy $ExistingVersion "${version}"
!macroend

Section
  StrCpy $PassiveMode 0
  !insertmacro CheckAction fresh 10
  !insertmacro CheckLegacy "" 50
  !insertmacro CheckNetwork ask 40
  StrCpy $TtgNetworkQuiet 1
  !insertmacro CheckNetwork skip 41
  StrCpy $TtgNetworkExplicit 1
  !insertmacro CheckNetwork install 42
  StrCpy $TtgNetworkExplicit 0
  StrCpy $TtgNetworkQuiet 0
  !insertmacro Installed "D:\Ttg" "0.3.2"
  !insertmacro CheckAction upgrade 28
  !insertmacro CheckLegacy "D:\Ttg" 51
  !insertmacro CheckNetwork ask 43
  StrCpy $TtgNetworkPrior "previous"
  !insertmacro CheckNetwork skip 44
  StrCpy $TtgNetworkPrior ""
  !insertmacro Installed "$PROGRAMFILES64\Ttg" "0.3.2"
  !insertmacro CheckAction upgrade 29
  !insertmacro CheckLegacy "" 52
  !insertmacro CheckNetwork skip 45
  StrCpy $TtgNetworkImage '$\"$PROGRAMFILES64\Ttg\ttg-network.exe$\"'
  !insertmacro CheckNetwork restore 46
  StrCpy $TtgNetworkImage '$\"D:\Ttg\ttg-network.exe$\"'
  !insertmacro CheckNetwork conflict 47
  StrCpy $TtgNetworkImage ""
  !insertmacro Installed "D:\Ttg" "0.2.0"
  !insertmacro CheckAction upgrade 11
  !insertmacro CheckLegacy "" 53
  !insertmacro Installed "C:\Program Files\Ttg" "0.3.0"
  !insertmacro CheckAction upgrade 12
  !insertmacro Installed "E:\统计 软件\Ttg" "0.3.1"
  !insertmacro CheckAction upgrade 27
  !insertmacro CheckLegacy "E:\统计 软件\Ttg" 54
  !insertmacro Installed "E:\统计 软件\Ttg" "0.3.3"
  !insertmacro CheckAction upgrade 55
  !insertmacro CheckLegacy "E:\统计 软件\Ttg" 56
  ; 0.3.4 候选版已经将网络管理程序分离，正常升级不重新标记主程序目录。
  !insertmacro Installed "E:\统计 软件\Ttg" "0.3.4"
  !insertmacro CheckAction upgrade 61
  !insertmacro CheckLegacy "" 62
  StrCpy $TtgNetworkPrior "previous"
  !insertmacro CheckNetwork skip 63
  StrCpy $TtgNetworkPrior ""
  !insertmacro Installed "E:\统计 软件\Ttg" "${VERSION}"
  !insertmacro CheckAction repair 13
  !insertmacro CheckLegacy "" 57
  StrCpy $TtgLegacyPrior "D:\Ttg"
  !insertmacro CheckLegacy "" 58
  StrCpy $TtgLegacyPrior "$INSTDIR"
  !insertmacro CheckLegacy "E:\统计 软件\Ttg" 59
  StrCpy $TtgLegacyPrior ""
  !insertmacro CheckNetwork ask 48
  StrCpy $ExistingVersion "65535.65535.65535"
  !insertmacro CheckAction downgrade 14
  StrCpy $ExistingVersion "0.2.0"
  StrCpy $INSTDIR "E:\Ttg"
  !insertmacro CheckAction conflict 15
  !insertmacro CheckLegacy "" 60
  !insertmacro Installed "D:\Ttg" "0.2.0"
  StrCpy $TtgBinary "other.exe"
  !insertmacro CheckAction conflict 16
  !insertmacro Installed "D:\Ttg" "0.2.0"
  StrCpy $TtgPublisher "Other"
  !insertmacro CheckAction conflict 17
  !insertmacro Installed "D:\Ttg" "0.2.0"
  StrCpy $TtgUninstall '$\"D:\Ttg\other.exe$\"'
  !insertmacro CheckAction conflict 18
  !insertmacro Installed "D:\Ttg" "0.2.0"
  StrCpy $WixSearchResult "msi"
  !insertmacro CheckAction conflict 19
  StrCpy $WixSearchResult ""
  StrCpy $ExistingVersion "0.0.0.0"
  !insertmacro CheckAction conflict 20
  StrCpy $ExistingVersion "0.2"
  !insertmacro CheckAction conflict 21
  StrCpy $ExistingVersion "0.02.1"
  !insertmacro CheckAction conflict 22
  StrCpy $ExistingVersion "0.a.1"
  !insertmacro CheckAction conflict 23
  StrCpy $ExistingVersion ""
  !insertmacro CheckAction conflict 24
  StrCpy $ExistingVersion "65536.0.1"
  !insertmacro CheckAction conflict 25
  !insertmacro TtgRequireClosed "$EXEDIR\absent.exe" "Ttg"
  !insertmacro TtgRequireClosed "$EXEDIR\inactive.exe" "Ttg"
  ${GetParameters} $4
  ${If} $4 == "/files"
    StrCpy $INSTDIR "$EXEDIR\另一个磁盘\有空格的 目录\Ttg"
    SetOutPath "$INSTDIR"
    !insertmacro TtgExtractNetwork ttg_test_files_failed
    SetOutPath "$INSTDIR"
    IfFileExists "$INSTDIR\TtgNetworkSetup.exe" ttg_test_files_failed
    IfFileExists "${TTG_NET_HELPER}" 0 ttg_test_files_failed
  ${ElseIf} $4 == "/cleanup"
    !insertmacro TtgRemoveNetworkFiles ttg_test_files_failed ttg_test_files_failed
    IfFileExists "${TTG_NET_HELPER}" ttg_test_files_failed
    IfFileExists "${TTG_NET_DIR}\ttg-network.exe" ttg_test_files_failed
    IfFileExists "${TTG_NET_DIR}\keep.txt" 0 ttg_test_files_failed
  ${EndIf}
  ${If} $4 == "/busy"
    ; 即使静默安装也不能强杀，必须拒绝替换并返回占用错误。
    !insertmacro TtgRequireClosed "$EXEPATH" "Ttg"
    SetErrorLevel 26
    Quit
  ${EndIf}
  SetErrorLevel 0
  Quit
ttg_test_files_failed:
  SetErrorLevel 49
SectionEnd
