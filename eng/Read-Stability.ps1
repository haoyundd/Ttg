#Requires -Version 7.0
# 由 stability.mjs 调用。只读当前测试机上的安装配对和进程计数，不向输出写入路径、窗口标题或进程号。
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
    [Parameter(Mandatory)][ValidatePattern('^[0-9A-F]{64}$')][string]$DesktopHash,
    [Parameter(Mandatory)][ValidatePattern('^[0-9A-F]{64}$')][string]$NetworkHash,
    [switch]$VerifyFiles
)
$ErrorActionPreference = 'Stop'
$installed = Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Ttg'
if ($installed.DisplayVersion -cne $Version -or $installed.TtgDesktopSHA256 -ne $DesktopHash -or
    $installed.TtgNetworkSHA256 -ne $NetworkHash) { throw '当前安装与候选包不符，不进行观测' }
$desktop = Join-Path $installed.InstallLocation.Trim('"') 'TtgDesktop.exe'
$system = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'Ttg'
$image = Join-Path $system 'ttg-network.exe'
$service = Get-CimInstance -ClassName Win32_Service -Filter "Name='TtgNetwork'" -Property State,PathName,ProcessId
if ($service.State -ne 'Running' -or $service.PathName -ne ('"' + $image + '"')) { throw '受测服务不可用或路径异常' }
$processes = @(Get-Process -Name TtgDesktop -ErrorAction SilentlyContinue)
if ($processes.Count -ne 1 -or $processes[0].Path -ne $desktop) { throw '需要唯一的已安装桌面进程' }
$main = $processes[0]
# 开始和结束都核对文件内容，平时只读计数器与注册信息，减少监测自身产生的磁盘负载。
if ($VerifyFiles) {
    if ((Get-FileHash -LiteralPath $desktop).Hash -ne $DesktopHash -or
        (Get-FileHash -LiteralPath $image).Hash -ne $NetworkHash -or
        (Get-FileHash -LiteralPath (Join-Path $system 'TtgNetworkSetup.exe')).Hash -ne $NetworkHash) {
        throw '运行中的程序或助手与候选包字节不一致'
    }
}
$all = @(Get-CimInstance -ClassName Win32_PerfRawData_PerfProc_Process -Filter "Name LIKE 'Ttg%' OR Name LIKE 'msedgewebview2%'" -Property IDProcess,CreatingProcessID,WorkingSetPrivate,PrivateBytes,PercentProcessorTime,HandleCount,ElapsedTime,Name)
$background = @($all | Where-Object { $_.IDProcess -in @($main.Id,$service.ProcessId) } | Sort-Object -Property IDProcess)
if ($background.Count -ne 2 -or @($background | Where-Object { $_.WorkingSetPrivate -le 0 }).Count) {
    throw '进程计数器不可用，不能按零用量记录'
}
# 只纳入属于 Ttg 的 WebView2 进程树。其他应用的浏览器进程不得计入。
$ids = @($main.Id)
do {
    $children = @($all | Where-Object { $_.Name -like 'msedgewebview2*' -and $_.CreatingProcessID -in $ids -and $_.IDProcess -notin $ids })
    if ($children.Count) { $ids += @($children.IDProcess) }
} while ($children.Count)
$web = @($all | Where-Object { $_.IDProcess -in $ids -and $_.IDProcess -ne $main.Id })
# 原始 ElapsedTime 是进程创建时刻。对两个进程的标记求摘要，只比较连续性。
$identity = ($background | ForEach-Object { "$($_.IDProcess)/$($_.ElapsedTime)" }) -join ','
[ordered]@{
    identity = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::ASCII.GetBytes($identity)))
    time = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    system = [Environment]::OSVersion.Version.ToString()
    processors = [Environment]::ProcessorCount
    window = $main.MainWindowHandle -ne 0
    cpuSeconds = ($background | Measure-Object -Property PercentProcessorTime -Sum).Sum / 10000000
    resident = ($background | Measure-Object -Property WorkingSetPrivate -Sum).Sum
    committed = ($background | Measure-Object -Property PrivateBytes -Sum).Sum
    handles = ($background | Measure-Object -Property HandleCount -Sum).Sum
    webProcesses = $web.Count
    webResident = [int64]($web | Measure-Object -Property WorkingSetPrivate -Sum).Sum
    webCommitted = [int64]($web | Measure-Object -Property PrivateBytes -Sum).Sum
} | ConvertTo-Json -Compress
