#Requires -Version 7.0
[CmdletBinding()]
param([switch]$InstallBrowser, [switch]$Package)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$priorPath = $env:Path
$priorFlags = $env:CARGO_ENCODED_RUSTFLAGS
$priorStore = $env:pnpm_config_store_dir
Push-Location -LiteralPath $root
try {
    # 支持只安装到用户目录、尚未修改系统 PATH 的 rustup。
    if (-not (Get-Command cargo.exe -ErrorAction SilentlyContinue)) {
        $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
    }
    if (-not $IsWindows -or -not [Environment]::Is64BitOperatingSystem) {
        throw '请在 Windows x64 检查桌面应用'
    }
    node.exe eng/check-version.mjs
    node.exe --test eng/validation.test.mjs
    $revision = git rev-parse --verify HEAD
    $clean = -not (git status --porcelain)
    $cache = Join-Path $root 'artifacts\pnpm-store'
    # 子命令也复用工程内缓存，避免 pnpm 在不可写的磁盘根目录尝试创建项目记录。
    $env:pnpm_config_store_dir = $cache
    pnpm.cmd install --frozen-lockfile --store-dir $cache
    if ($InstallBrowser) {
        pnpm.cmd exec playwright install chromium --only-shell
    }
    cargo.exe fmt --all --check
    cargo.exe clippy --locked --workspace --all-targets -- -D warnings
    cargo.exe test --locked --workspace
    pnpm.cmd lint
    pnpm.cmd build
    pnpm.cmd test
    if ($Package) {
        # 打包使用 Vite 实际输出清单和当前锁定的 Windows 依赖图，缺失许可时停止。
        node.exe eng/prepare-notices.mjs
        # 服务镜像单独构建。安装包只内置固定位置的安装助手，验收流程不会注册服务。
        & (Join-Path $PSScriptRoot 'Prepare-Installer.ps1')
        # 即便剥离符号，Rust 的 panic 位置仍会保留依赖源码路径。只对发布构建匿名化，兼容含空格的 Windows 路径。
        $flags = @()
        if ($priorFlags) { $flags = @($priorFlags) }
        elseif ($env:RUSTFLAGS) { $flags = @($env:RUSTFLAGS.Trim() -split '\s+') }
        $maps = @("--remap-path-prefix=$env:USERPROFILE=/build/home", "--remap-path-prefix=$root=/build/ttg")
        $env:CARGO_ENCODED_RUSTFLAGS = (@($flags) + $maps) -join [char]31
        # 独立服务静态链接 MSVC 运行库，避免没有安装 VC++ 可再发行组件的机器无法启动服务。
        cargo.exe rustc --locked -p ttg-network --bin ttg-network --release -- -C target-feature=+crt-static
        pnpm.cmd exec tauri build --ci --config src-tauri/installer.json --bundles nsis -- --locked
        $version = (Get-Content -LiteralPath package.json -Raw | ConvertFrom-Json).version
        $name = "Ttg_$($version)_x64-setup.exe"
        $installer = Join-Path $root "target\release\bundle\nsis\$name"
        $sevenZip = (Get-Command 7z.exe -ErrorAction SilentlyContinue).Source
        if (-not $sevenZip) { $sevenZip = Join-Path $env:ProgramFiles '7-Zip\7z.exe' }
        if (-not (Test-Path -LiteralPath $sevenZip)) { throw '需要 7-Zip 校验 NSIS 包内容' }
        $stage = Join-Path $root ('artifacts\checks\' + [guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Path $stage | Out-Null
        # 7-Zip 会保留 NSIS 的符号目录。精确匹配还能防止助手意外回到自定义主程序目录。
        & $sevenZip e $installer "-o$stage" TtgDesktop.exe '$PROGRAMFILES64\Ttg\TtgNetworkSetup.exe' `
            'Ttg-licenses\LICENSE.txt' 'Ttg-licenses\THIRD-PARTY-NOTICES.txt' 'Ttg-licenses\Rust-Std-Notices.html' -y
        node.exe eng/check-package.mjs $stage $installer
        & (Join-Path $PSScriptRoot 'Test-Upgrade.ps1') -Stage $stage
        $destination = Join-Path $root "artifacts\$version"
        New-Item -ItemType Directory -Path $destination -Force | Out-Null
        Copy-Item -LiteralPath $installer -Destination $destination
        $hash = (Get-FileHash -LiteralPath (Join-Path $destination $name) -Algorithm SHA256).Hash
        if ($hash -ne (Get-FileHash -LiteralPath $installer).Hash) { throw '交付文件校验失败' }
        "$hash  $name" | Set-Content -LiteralPath (Join-Path $destination "$name.sha256") -Encoding ascii
        # 只有来自同一干净提交的全流程验收产物才可交付，避免把旧的可执行文件挂到新标签下。
        $verified = $clean -and $revision -eq (git rev-parse HEAD) -and -not (git status --porcelain)
        $record = [ordered]@{
            version = $version; commit = $revision; verified = [bool]$verified
            name = $name; sha256 = $hash; bytes = (Get-Item -LiteralPath $installer).Length
            desktopSha256 = (Get-FileHash -LiteralPath (Join-Path $stage 'TtgDesktop.exe')).Hash
            networkSha256 = (Get-FileHash -LiteralPath (Join-Path $stage 'TtgNetworkSetup.exe')).Hash
        }
        $record | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $destination 'build.json') -Encoding utf8NoBOM
        if ($verified) {
            node.exe eng/candidate.mjs archive $destination (Join-Path $root 'artifacts\candidates')
        } else {
            Write-Warning '工作区未锁定到单一干净提交，本次构建仅供开发检查，未生成验收归档。'
        }
        Write-Output "已校验 $name  SHA-256 $hash"
    }
} finally {
    Pop-Location
    $env:Path = $priorPath
    $env:CARGO_ENCODED_RUSTFLAGS = $priorFlags
    $env:pnpm_config_store_dir = $priorStore
}
