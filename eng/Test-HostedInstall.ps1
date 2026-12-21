#Requires -Version 7.0
# 仅在官方仓库的一次性 GitHub 托管 Windows 虚拟机中测试静默安装，不在开发机申请提权。
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if (!$IsWindows -or $env:GITHUB_ACTIONS -cne 'true' -or $env:TTG_TEST_HOST -cne 'github-hosted' -or
    $env:GITHUB_EVENT_NAME -cne 'push' -or $env:GITHUB_REPOSITORY -cne 'haoyundd/Ttg' -or
    $env:GITHUB_REF -cnotmatch '^refs/(heads/main|tags/v\d+\.\d+\.\d+)$') {
    throw '只允许在 Ttg 主分支或正式标签的 GitHub 托管 Windows 任务中验收安装。'
}
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = [Security.Principal.WindowsPrincipal]::new($identity)
if (!$principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw '验收机缺少预置安装权限。测试不会申请额外权限。'
}
$root = Split-Path $PSScriptRoot -Parent
$machine = Join-Path $env:ProgramFiles 'Ttg'
$profileRoot = Join-Path $env:LOCALAPPDATA 'Ttg'
$registration = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Ttg'
$service = 'HKLM:\SYSTEM\CurrentControlSet\Services\TtgNetwork'
foreach ($path in @($machine, $profileRoot, $registration, $service, 'HKLM:\SOFTWARE\Ttg\Ttg')) {
    if (Test-Path -LiteralPath $path) { throw '验收机已有 Ttg 痕迹，停止安装。' }
}
if (Get-Process -Name TtgDesktop,ttg-network -ErrorAction SilentlyContinue) {
    throw '验收机上已运行 Ttg。'
}
$version = (Get-Content -Raw -LiteralPath (Join-Path $root 'package.json') | ConvertFrom-Json).version
$folder = Join-Path $root "artifacts\$version"
$build = Get-Content -Raw -LiteralPath (Join-Path $folder 'build.json') | ConvertFrom-Json
if (!$build.verified -or $build.commit -cne $env:GITHUB_SHA -or $build.version -cne $version -or
    $build.name -cne "Ttg_$($version)_x64-setup.exe") { throw '安装包与当前已验证提交不符。' }
$installer = Join-Path $folder $build.name
$stage = Join-Path $env:RUNNER_TEMP ("ttg-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $stage | Out-Null
$custom = Join-Path $stage '自定义 目录\Ttg'
$helper = Join-Path $machine 'TtgNetworkSetup.exe'
$image = Join-Path $machine 'ttg-network.exe'
$database = Join-Path $profileRoot 'v2\usage.db'

# 对实际文件进行校验，覆盖安装器、主程序、网络组件和合成数据的保留情况。
function Assert-TtgDigest([string]$Path, [string]$Expected) {
    if (!(Test-Path -LiteralPath $Path -PathType Leaf) -or
        (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $Expected) {
        throw "文件缺失或摘要不匹配 $([IO.Path]::GetFileName($Path))"
    }
}

# 只使用静默参数，不启动客户端，不触发首次使用、自启设置或网页采集。
function Invoke-TtgSetup([string]$Path, [string]$Options) {
    $process = Start-Process -FilePath $Path -ArgumentList $Options -WindowStyle Hidden -PassThru -Wait
    if ($process.ExitCode -ne 0) { throw "安装程序返回 $($process.ExitCode)" }
    if (Get-Process -Name TtgDesktop -ErrorAction SilentlyContinue) { throw '静默安装意外启动了客户端。' }
}

# 检查记录与落地文件一致。只读服务状态并立即释放句柄，以免影响下一次卸载。
function Assert-TtgInstall([string]$Directory, [bool]$Enabled) {
    $record = Get-ItemProperty -LiteralPath $registration
    if ($record.DisplayVersion -cne $version -or $record.InstallLocation -ne ('"' + $Directory + '"') -or
        $record.TtgDesktopSHA256 -ne $build.desktopSha256 -or $record.TtgNetworkSHA256 -ne $build.networkSha256) {
        throw '实际安装记录与本次构建或目标目录不一致。'
    }
    Assert-TtgDigest (Join-Path $Directory 'TtgDesktop.exe') $build.desktopSha256
    Assert-TtgDigest $helper $build.networkSha256
    Assert-TtgDigest $database $baseline
    if ($Directory -ne $machine -and (Test-Path -LiteralPath (Join-Path $Directory 'ttg-network.exe'))) {
        throw '已核实的旧网络副本未清理。'
    }
    if ($Enabled) {
        Assert-TtgDigest $image $build.networkSha256
        $entry = Get-ItemProperty -LiteralPath $service
        if ($entry.ImagePath -ne ('"' + $image + '"') -or $entry.Start -ne 2) { throw '服务路径或启动方式不正确。' }
        $controller = Get-Service -Name TtgNetwork
        try {
            if ($controller.Status -ne 'Running') { throw '服务未运行。' }
        } finally { $controller.Dispose() }
    } elseif (Test-Path -LiteralPath $service) { throw '未选择分应用统计却安装了服务。' }
}

# 仅运行已经核实的本次卸载器，并检查相同位置的组件和数据库。
function Test-TtgUninstall([string]$Directory) {
    Invoke-TtgSetup (Join-Path $Directory 'uninstall.exe') '/S'
    foreach ($path in @($registration, $service, $image, $helper, (Join-Path $Directory 'TtgDesktop.exe'))) {
        if (Test-Path -LiteralPath $path) { throw "卸载未清理 $([IO.Path]::GetFileName($path))" }
    }
    Assert-TtgDigest $database $baseline
}

Assert-TtgDigest $installer $build.sha256
# 旧版取自本仓库已公开的固定附件，文件变化立即中止，校验前不得执行。
$old = Join-Path $stage 'Ttg_0.3.1_x64-setup.exe'
Invoke-WebRequest -Uri 'https://github.com/haoyundd/Ttg/releases/download/v0.3.1/Ttg_0.3.1_x64-setup.exe' -OutFile $old -TimeoutSec 60 -MaximumRetryCount 2
Assert-TtgDigest $old 'DCA1979AC9B60C579913B707C070EB866E4B8EBCAF6C0E8842A672A8B9E0D676'
Invoke-TtgSetup $old "/S /D=$custom"
if ((Get-ItemProperty -LiteralPath $registration).DisplayVersion -cne '0.3.1' -or
    !(Test-Path -LiteralPath (Join-Path $custom 'ttg-network.exe'))) { throw '旧版自定义路径样本未建立。' }

# 只在空白临时账户创建一份合成库，另由 Rust 集成测试负责打开旧库和验证内容迁移。
New-Item -ItemType Directory -Path (Split-Path $database -Parent) | Out-Null
@'
const { DatabaseSync } = require('node:sqlite')
const { readFileSync } = require('node:fs')
const db = new DatabaseSync(process.argv[2])
db.exec(readFileSync('crates/storage/src/schema.sql','utf8'))
db.exec(readFileSync('crates/storage/src/web.sql','utf8'))
db.exec("INSERT INTO preferences VALUES(1,'{}'); INSERT INTO activity VALUES(60,120,1,'sample'); INSERT INTO network VALUES(60,200,50,60,60,0,0)")
db.close()
'@ | node.exe - $database
$baseline = (Get-FileHash -LiteralPath $database).Hash
Invoke-TtgSetup $installer "/S /D=$custom"
Assert-TtgInstall $custom $false
Write-Host "PASS 0.3.1 -> $version, custom location, database and opt-out preserved"
Invoke-TtgSetup $installer "/S /TtgNetwork /D=$custom"
Assert-TtgInstall $custom $true
Invoke-TtgSetup $installer "/S /D=$custom"
Assert-TtgInstall $custom $true
Test-TtgUninstall $custom
Write-Host 'PASS optional service install, repair, removal and data preservation'
Invoke-TtgSetup $installer "/S /D=$machine"
Assert-TtgInstall $machine $false
Test-TtgUninstall $machine
Write-Host 'PASS fresh default installation and uninstall without service'
