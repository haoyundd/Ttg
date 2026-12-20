#Requires -Version 7.0
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Stage)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
# 使用刚构建正式安装包的 Tauri 工具目录。测试程序不读写系统安装记录、不运行桌面端或服务。
$installer = Get-Content -Raw -LiteralPath (Join-Path $root 'target\release\nsis\x64\installer.nsi')
# 以本次打包的目标版本验证升级，避免一直测试旧版安装器的修复分支。
$version = [regex]::Match($installer, '(?m)^!define VERSION "(\d+\.\d+\.\d+)"').Groups[1].Value
if (-not $version) { throw '未识别到本次安装包的版本' }
$plugins = [regex]::Match($installer, '(?m)^!addplugindir "([^"]+nsis_tauri_utils-[^"]+)"').Groups[1].Value
if (-not $plugins -or !(Test-Path -LiteralPath (Join-Path $plugins 'nsis_tauri_utils.dll'))) {
    throw '找不到与安装器一致的 NSIS 版本比较插件'
}
$tools = [IO.Path]::GetFullPath((Join-Path $plugins '..\..\..\..'))
$compiler = Join-Path $tools 'NSIS-3.13\makensis.exe'
if (!(Test-Path -LiteralPath $compiler)) { throw '请核对 Tauri CLI 的 NSIS 版本' }
& $compiler /V2 /INPUTCHARSET UTF8 "/DVERSION=$version" "/DPLUGINPATH=$plugins" "/DCHECKDIR=$Stage" (Join-Path $PSScriptRoot 'upgrade-test.nsi')
if ($LASTEXITCODE) { throw '升级规则测试包编译失败' }
$test = Join-Path $Stage 'TtgUpgradeTest.exe'
Copy-Item -LiteralPath $test -Destination (Join-Path $Stage 'inactive.exe')
# 仅启动本脚本生成的无安装动作测试程序，分别验证空闲文件与被占用的文件。
foreach ($case in @(@{ Arg='/idle'; Exit=0 }, @{ Arg='/busy'; Exit=32 }, @{ Arg='/files'; Exit=0 }, @{ Arg='/files'; Exit=0 }, @{ Arg='/cleanup'; Exit=0 })) {
    $dummy = Join-Path $Stage '模拟系统目录\Ttg'
    if ($case.Arg -eq '/cleanup') {
        # 普通文本代替服务镜像，同时验证无关文件得以保留。
        'test' | Set-Content -LiteralPath (Join-Path $dummy 'ttg-network.exe')
        'preserve' | Set-Content -LiteralPath (Join-Path $dummy 'keep.txt')
    }
    $result = Start-Process -FilePath $test -ArgumentList $case.Arg -WindowStyle Hidden -PassThru -Wait
    if ($result.ExitCode -ne $case.Exit) { throw "升级规则验收失败 $($case.Arg)，场景编号 $($result.ExitCode)" }
    if ($case.Arg -eq '/files') {
        $helper = (Get-FileHash -LiteralPath (Join-Path $dummy 'TtgNetworkSetup.exe')).Hash
        if ($helper -cne (Get-FileHash -LiteralPath (Join-Path $Stage 'TtgNetworkSetup.exe')).Hash) {
            throw '模拟目录的管理程序与实际发布包不匹配'
        }
    }
}
Write-Host '已验证安装、升级、修复、降级、异常记录、文件占用以及自定义目录下网络服务的安装选择'
