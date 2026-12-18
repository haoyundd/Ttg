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

# 用户取消关闭 Ttg 时，原有服务应保持不变。先经系统确认关闭进程，再执行服务钩子。
$hooks = '(?ms)^(  !ifmacrodef NSIS_HOOK_PRE(?:UN)?INSTALL\n.*?^  !endif)\n\n(  !insertmacro CheckIfAppIsRunning [^\n]+)'
if ([regex]::Matches($template,$hooks).Count -ne 2) { throw '未找到安装与卸载前置钩子' }
$template = [regex]::Replace($template,$hooks,('$2' + [Environment]::NewLine + '$1'))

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
