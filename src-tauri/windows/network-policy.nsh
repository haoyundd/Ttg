; 安装器和无副作用的验收程序共用决策。既有自定义目录首次具备安装能力时才重新询问。
Var TtgNetworkImage
Var TtgNetworkPlan
Var TtgNetworkPrior
Var TtgNetworkQuiet
Var TtgNetworkExplicit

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
