#Requires -Version 7.2
[CmdletBinding()]
param([switch]$Package)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# PowerShell 默认不会在外部命令返回非零时中断，所有检查都显式核对退出码。
function Invoke-TtgDotNet([string[]]$Arguments) {
    & dotnet @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "dotnet $($Arguments[0]) 失败，退出码 $LASTEXITCODE。"
    }
}

# 只在打包时复制再分发组件的许可信息，产品运行时无需网络请求。
function Copy-TtgNotices([string]$Destination) {
    $assets = Get-Content -LiteralPath 'src/Ttg.Desktop/obj/project.assets.json' -Raw | ConvertFrom-Json -AsHashtable
    $packages = @($assets.packageFolders.Keys)[0]
    $config = Get-Content -LiteralPath (Join-Path $Destination 'Ttg.runtimeconfig.json') -Raw | ConvertFrom-Json
    $runtime = ($config.runtimeOptions.includedFrameworks | Where-Object name -eq Microsoft.NETCore.App).version
    $notices = Join-Path $Destination 'licenses'
    New-Item -Path $notices -ItemType Directory | Out-Null
    $source = Join-Path $packages "microsoft.netcore.app.runtime.win-x64/$runtime"
    Copy-Item -LiteralPath (Join-Path $source 'LICENSE.TXT') -Destination (Join-Path $notices 'DOTNET-MIT.txt')
    Copy-Item -LiteralPath (Join-Path $source 'THIRD-PARTY-NOTICES.TXT') -Destination $notices
    Copy-Item -LiteralPath (Join-Path $packages "microsoft.windowsdesktop.app.runtime.win-x64/$runtime/LICENSE") -Destination (Join-Path $notices 'WindowsDesktop-LICENSE.txt')

    $entries = foreach ($item in $assets.libraries.Values) {
        if ($item.type -ne 'package') { continue }
        $directory = Join-Path $packages $item.path
        $packageFile = Get-ChildItem -LiteralPath $directory -File -Filter '*.nuspec' | Select-Object -First 1
        [xml]$xml = Get-Content -LiteralPath $packageFile.FullName -Raw
        $info = $xml.package.metadata
        "$($info.id) $($info.version) | $($info.license.InnerText) | $($info.copyright)"
    }
    $entries | Sort-Object | Set-Content -LiteralPath (Join-Path $notices 'NuGet.txt') -Encoding utf8
    $apache = Join-Path $notices 'Apache-2.0.txt'
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'licenses/Apache-2.0.txt') -Destination $apache
    if ((Get-FileHash -LiteralPath $apache -Algorithm SHA256).Hash -ne 'CFC7749B96F63BD31C3C42B5C471BF756814053E847C10F3EB003417BC523D30') {
        throw 'Apache 2.0 许可文件校验失败。'
    }
}

function New-TtgPackage {
    # 每次打包使用全新目录，防止旧二进制、数据库或测试记录混入发布包。
    $release = Join-Path $PWD "artifacts/release/$(Get-Date -Format 'yyyyMMdd-HHmmss-fff')"
    $folder = Join-Path $release 'Ttg'
    New-Item -ItemType Directory -Path $folder | Out-Null
    Invoke-TtgDotNet @('publish', 'src/Ttg.Desktop', '-c', 'Release', '-p:PublishProfile=Windows-x64',
        '-p:RestoreLockedMode=true', '-p:DebugSymbols=false', '-p:DebugType=None', '-o', $folder)
    Copy-TtgNotices $folder
    foreach ($file in @('Ttg.exe', 'Ttg.dll', 'Ttg.Core.dll', 'Ttg.Windows.dll', 'Ttg.Data.dll', 'coreclr.dll',
            'PresentationFramework.dll', 'e_sqlite3.dll', 'Microsoft.Diagnostics.Tracing.TraceEvent.dll')) {
        if (!(Test-Path -LiteralPath (Join-Path $folder $file) -PathType Leaf)) {
            throw "发布包缺少 $file。"
        }
    }
    $files = @(Get-ChildItem -LiteralPath $folder -File -Recurse -Force)
    $unexpected = $files | Where-Object { $_.Name -match '\.(pdb|etl|db|sqlite|log|dmp|pfx|snk)$|Ttg\.NetworkCheck|xunit|testhost' }
    if ($unexpected) { throw "发布包混入了非发布文件 $($unexpected.Name -join ', ')。" }

    $version = ([xml](Get-Content 'Directory.Build.props' -Raw)).Project.PropertyGroup.Version
    $zip = Join-Path $release "Ttg-$version-win-x64.zip"
    [IO.Compression.ZipFile]::CreateFromDirectory($folder, $zip, [IO.Compression.CompressionLevel]::Optimal, $true)
    $readBack = [IO.Compression.ZipFile]::OpenRead($zip)
    try {
        $manifest = @{}
        foreach ($entry in $readBack.Entries) {
            if (!$entry.Name) { continue }
            $inputStream = $entry.Open()
            try {
                $manifest[$entry.FullName] = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($inputStream))
            } finally { $inputStream.Dispose() }
        }
        if ($manifest.Count -ne $files.Count) { throw '压缩包文件数不匹配。' }
        foreach ($file in $files) {
            $relative = [IO.Path]::GetRelativePath($release, $file.FullName).Replace('\', '/')
            if ($manifest[$relative] -ne (Get-FileHash -LiteralPath $file.FullName).Hash) {
                throw "压缩包文件校验失败 $relative。"
            }
        }
    } finally { $readBack.Dispose() }
    $checksum = (Get-FileHash -LiteralPath $zip).Hash.ToLowerInvariant()
    "$checksum  $([IO.Path]::GetFileName($zip))" | Set-Content -LiteralPath "$zip.sha256" -Encoding ascii
    Write-Output "已校验 $($files.Count) 个文件。"
    Write-Output "启动程序 $(Join-Path $folder 'Ttg.exe')"
    Write-Output "压缩包 $zip"
    Write-Output "SHA256 $checksum"
}

Push-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
try {
    Invoke-TtgDotNet @('restore', 'Ttg.slnx', '--locked-mode')
    Invoke-TtgDotNet @('format', 'Ttg.slnx', '--verify-no-changes', '--no-restore')
    Invoke-TtgDotNet @('build', 'Ttg.slnx', '-c', 'Release', '--no-restore', '--nologo')
    Invoke-TtgDotNet @('test', 'Ttg.slnx', '-c', 'Release', '--no-build', '--nologo')
    if ($Package) { New-TtgPackage }
} finally {
    Pop-Location
}
