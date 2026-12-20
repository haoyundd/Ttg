; 安装器和无副作用的验收程序共用决策。既有自定义目录首次具备安装能力时才重新询问。
Var TtgNetworkImage
Var TtgNetworkPlan
Var TtgNetworkPrior
Var TtgNetworkQuiet
Var TtgNetworkExplicit
Var TtgLegacyPrior
Var TtgLegacyLocation

; 仅在已有安装记录确认为旧自定义目录时标记。修复只能重试同一路径上尚未完成的清理。
!macro TtgLegacyPolicy
Function TtgDecideLegacy
  StrCpy $TtgLegacyLocation ""
  StrCmp $INSTDIR "" ttg_legacy_end
  StrCmp $INSTDIR "$PROGRAMFILES64\Ttg" ttg_legacy_end
  StrCmp $TtgLocation '$\"$INSTDIR$\"' 0 ttg_legacy_end
  StrCmp $TtgAction "repair" ttg_legacy_retry
  StrCmp $TtgAction "upgrade" 0 ttg_legacy_end
  StrCmp $ExistingVersion "0.3.1" ttg_legacy_mark
  StrCmp $ExistingVersion "0.3.2" ttg_legacy_mark
  StrCmp $ExistingVersion "0.3.3" ttg_legacy_mark
ttg_legacy_retry:
  StrCmp $TtgLegacyPrior $INSTDIR 0 ttg_legacy_end
ttg_legacy_mark:
  StrCpy $TtgLegacyLocation "$INSTDIR"
ttg_legacy_end:
FunctionEnd
!macroend

!macro TtgNetworkPolicy
Function TtgDecideNetwork
  StrCpy $TtgNetworkPlan "conflict"
  StrCmp $TtgNetworkImage "" ttg_net_absent
  StrCmp $TtgNetworkImage '$\"$PROGRAMFILES64\Ttg\ttg-network.exe$\"' 0 ttg_net_end
  StrCpy $TtgNetworkPlan "restore"
  Return
ttg_net_absent:
  StrCpy $TtgNetworkPlan "install"
  StrCmp $TtgNetworkExplicit 1 ttg_net_end
  StrCpy $TtgNetworkPlan "skip"
  StrCmp $TtgNetworkQuiet 1 ttg_net_end
  StrCmp $TtgAction "upgrade" 0 ttg_net_ask
  StrCmp $TtgNetworkPrior "" 0 ttg_net_end
  StrCmp $INSTDIR "$PROGRAMFILES64\Ttg" ttg_net_end
ttg_net_ask:
  StrCpy $TtgNetworkPlan "ask"
ttg_net_end:
FunctionEnd
!macroend
