#Requires -Version 7.0
# 仅准备安装包模板，不运行安装器、服务或修改注册表。
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$version = '2.13.1'
$digest = 'E313B8AF98F5359F0008AEFF78138E3B29E905537D79A30F4C709EACCECF4C10'
$cli = Get-Content -LiteralPath (Join-Path $root 'node_modules/@tauri-apps/cli/package.json') -Raw | ConvertFrom-Json
if ($cli.version -ne $version) { throw '更新 Tauri CLI 后请重新核对安装模板和卸载路径' }

# 与锁文件中的 CLI 相同版本。按 SHA-256 校验后才可进入 NSIS 编译，缓存便于离线重打包。
$cache = Join-Path $root 'artifacts'
New-Item -Path $cache -ItemType Directory -Force | Out-Null
$source = Join-Path $cache "nsis-tauri-$version.nsi"
if (-not (Test-Path -LiteralPath $source)) {
    $url = "https://raw.githubusercontent.com/tauri-apps/tauri/tauri-cli-v$version/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi"
    $bytes = (Invoke-WebRequest -Uri $url -TimeoutSec 40 -MaximumRetryCount 2).Content
    if ($bytes -is [string]) { $bytes = [Text.Encoding]::UTF8.GetBytes($bytes) }
    if ([Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([byte[]]$bytes)) -ne $digest) {
        throw '下载的 NSIS 模板校验失败'
    }
    [IO.File]::WriteAllBytes($source, $bytes)
}
if ((Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash -ne $digest) {
    throw '安装模板校验失败，中止构建'
}
$template = [IO.File]::ReadAllText($source)

# 双击、静默和 /UPDATE 共用一条升级路径。旧版卸载器会清除启动项，不能让它参与覆盖安装。
$reinstall = 'Page custom PageReinstall PageLeaveReinstall'
$directory = "!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive`n!insertmacro MUI_PAGE_DIRECTORY"
$guard = $template.IndexOf('  ; Abort downgrades if they are disabled', [StringComparison]::Ordinal)
$endGuard = $template.IndexOf("FunctionEnd", $guard, [StringComparison]::Ordinal)
if (!$template.Contains($reinstall) -or !$template.Contains($directory) -or $guard -lt 0 -or $endGuard -le $guard) {
    throw '无法定位升级选择页和版本检查逻辑'
}
$template = $template.Remove($guard, $endGuard - $guard).Insert($guard, "  Call TtgDetectExisting`n")
$template = $template.Replace($reinstall, '!insertmacro TtgMaintenancePages')
$template = $template.Replace($directory, $directory.Replace('SkipIfPassive', 'TtgDirectoryPage'))
$template = $template.Replace('!insertmacro MUI_PAGE_WELCOME', '!define MUI_WELCOMEPAGE_TEXT "$TtgWelcome"' + "`n!insertmacro MUI_PAGE_WELCOME")

# 同名主程序已经过身份核对。升级时保留原有快捷方式，不显示无效的“创建快捷方式”复选框。
$template = $template.Replace('!define MUI_FINISHPAGE_NOAUTOCLOSE', '!define MUI_FINISHPAGE_NOAUTOCLOSE' + "`n!define MUI_PAGE_CUSTOMFUNCTION_SHOW TtgFinishShow")
$template = $template.Replace('!insertmacro MUI_PAGE_FINISH', "!insertmacro MUI_PAGE_FINISH`n!insertmacro TtgFinishPage")
# 默认的“删除应用数据”只清理 WebView 缓存，不能让用户误以为会删除使用记录和升级备份。
$template = $template.Replace('!define MUI_PAGE_CUSTOMFUNCTION_SHOW un.ConfirmShow', '!define MUI_UNCONFIRMPAGE_TEXT_TOP "卸载将移除 Ttg 程序及已安装的网络服务。当前账户的统计、偏好和备份将保留。若需清除，请在卸载前到设置中管理数据。"')
$template = $template.Replace('!define MUI_PAGE_CUSTOMFUNCTION_LEAVE un.ConfirmLeave', '')

# 用户取消关闭 Ttg 时，原有服务应保持不变。先经系统确认关闭进程，再执行服务钩子。
$hooks = '(?ms)^(  !ifmacrodef NSIS_HOOK_PRE(?:UN)?INSTALL\n.*?^  !endif)\n\n(  !insertmacro CheckIfAppIsRunning [^\n]+)'
if ([regex]::Matches($template,$hooks).Count -ne 2) { throw '未找到安装与卸载前置钩子' }
$template = [regex]::Replace($template,$hooks,('$2' + [Environment]::NewLine + '$1'))

$template = $template.Replace('!insertmacro CheckIfAppIsRunning ', '!insertmacro TtgRequireClosed ')

# Tauri 默认按产品名删除当前用户启动项，改由 hooks.nsh 核对完整命令后清理。
$start = $template.IndexOf('  ; Removes the Autostart entry', [StringComparison]::Ordinal)
$end = $template.IndexOf('  ; Delete app data if the checkbox', [StringComparison]::Ordinal)
if ($start -lt 0 -or $end -le $start) { throw '未定位默认启动项清理逻辑' }
$template = $template.Remove($start, $end - $start)
if ($template.Contains('DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run"')) {
    throw '卸载模板仍直接删除同名启动项'
}
$gen = Join-Path $root 'src-tauri/gen'
New-Item -ItemType Directory -Path $gen -Force | Out-Null
[IO.File]::WriteAllText((Join-Path $gen 'installer.nsi'), $template, [Text.UTF8Encoding]::new($false))
