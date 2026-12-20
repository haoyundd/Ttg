#Requires -Version 7.0
# 默认只做本地交付检查。指定 -Publish 才使用当前进程的 GH_TOKEN 发布，不推送分支或创建标签。
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
    [string]$Notes,
    [switch]$Publish
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = Split-Path $PSScriptRoot -Parent
$repo = 'haoyundd/Ttg'
$api = "https://api.github.com/repos/$repo"
$tag = "v$Version"

# 带认证的请求仅发往本仓库的 GitHub API，禁止重定向和隐式重试写请求。
function Invoke-ReleaseApi {
    param([string]$Path, [string]$Method = 'GET', [hashtable]$Body, [string]$Asset)
    $request = @{
        Method = $Method; Headers = $headers; Uri = "$api/$Path"
        MaximumRedirection = 0; TimeoutSec = 90
    }
    if ($Body) {
        $request.Body = $Body | ConvertTo-Json -Depth 4 -Compress
        $request.ContentType = 'application/json; charset=utf-8'
    }
    if ($Asset) {
        $name = [Uri]::EscapeDataString([IO.Path]::GetFileName($Asset))
        $request.Uri = "https://uploads.github.com/repos/$repo/$Path" + "?name=$name"
        $request.InFile = $Asset
        $request.ContentType = if ($Asset.EndsWith('.exe')) { 'application/octet-stream' } else { 'text/plain' }
    }
    Invoke-RestMethod @request
}

# 在创建草稿和转为公开前分别确认 main 及标签未发生变化。允许轻量或附注标签。
function Assert-ReleaseRefs {
    $refs = git ls-remote origin 'refs/heads/main' "refs/tags/$tag" "refs/tags/$tag^{}"
    $prefix = $revision + [char]9
    if ($refs -cnotcontains ($prefix + 'refs/heads/main') -or
        ($refs -cnotcontains ($prefix + "refs/tags/$tag") -and $refs -cnotcontains ($prefix + "refs/tags/$tag^{}"))) {
        throw "远端 main 和 $tag 必须都指向 $revision"
    }
}

Push-Location -LiteralPath $root
try {
    node.exe eng/check-version.mjs $Version
    $revision = git rev-parse --verify HEAD
    $dir = Join-Path $root "artifacts\$Version"
    $record = Get-Content -LiteralPath (Join-Path $dir 'build.json') -Raw | ConvertFrom-Json
    $file = "Ttg_$($Version)_x64-setup.exe"
    $installer = Join-Path $dir $file
    $checksum = "$installer.sha256"
    if ((git status --porcelain) -or !$record.verified -or $record.commit -cne $revision -or
        $record.version -cne $Version -or $record.name -cne $file) {
        throw '当前代码与验收记录不匹配。请从已提交的干净工作区运行 eng/Verify.ps1 -Package'
    }
    $digest = (Get-FileHash -Algorithm SHA256 -LiteralPath $installer).Hash
    if ($record.sha256 -ne $digest -or $record.bytes -ne (Get-Item -LiteralPath $installer).Length -or
        [IO.File]::ReadAllText($checksum).TrimEnd() -cne "$digest  $file") {
        throw '安装包或 SHA-256 校验文件发生变化，已停止发布'
    }
    # 发布前再次确认验收副本与当前交付目录一致。只核对，不自动补建或替换归档。
    node.exe eng/candidate.mjs verify $dir (Join-Path $root 'artifacts\candidates')
    Write-Host "已核对 $tag  $revision  $file  $digest"
    if (!$Publish) { return }
    if (!$env:GH_TOKEN -or [string]::IsNullOrWhiteSpace($Notes)) {
        throw '正式发布需要为当前进程提供 GH_TOKEN，并通过 -Notes 指定发布说明正文'
    }
    if ((git remote get-url origin) -cne "https://github.com/$repo.git") {
        throw '当前 origin 不是 Ttg 的官方仓库'
    }
    $headers = @{
        'User-Agent' = 'Ttg-Release'; Accept = 'application/vnd.github+json'
        Authorization = "Bearer $env:GH_TOKEN"; 'X-GitHub-Api-Version' = '2022-11-28'
    }
    Assert-ReleaseRefs
    $checks = Invoke-ReleaseApi "actions/workflows/verify.yml/runs?branch=main&event=push&head_sha=$revision"
    $ci = $checks.workflow_runs | Where-Object { $_.head_sha -ceq $revision } | Select-Object -First 1
    if ($ci.conclusion -cne 'success') { throw '等待该提交的 Windows CI 通过后再发布' }

    # 中断后仅复用同一提交的同名草稿。不删文件、不覆盖已发布版本。
    $releases = Invoke-ReleaseApi 'releases?per_page=100'
    $draft = @($releases | Where-Object { $_.tag_name -ceq $tag })
    if ($draft.Count -eq 0) {
        $draft = Invoke-ReleaseApi 'releases' 'POST' @{
            tag_name = $tag; name = "Ttg $Version"; target_commitish = $revision
            draft = $true; prerelease = $false; body = $Notes
        }
    } elseif ($draft.Count -eq 1) { $draft = $draft[0] } else { throw '存在重复的发布记录' }
    if (!$draft.draft -or $draft.target_commitish -cne $revision -or $draft.tag_name -cne $tag) {
        throw '该版本已经发布或草稿关联的提交不匹配，拒绝覆盖'
    }
    $id = [long]$draft.id
    $expected = @{}
    foreach ($asset in @($installer, $checksum)) {
        $item = Get-Item -LiteralPath $asset
        $expected[$item.Name] = 'sha256:' + (Get-FileHash -LiteralPath $asset -Algorithm SHA256).Hash
        $upload = $draft.assets | Where-Object { $_.name -ceq $item.Name }
        if (!$upload) { $upload = Invoke-ReleaseApi "releases/$id/assets" 'POST' -Asset $asset }
        if ($upload.state -cne 'uploaded' -or $upload.size -ne $item.Length -or
            $upload.name -cne $item.Name -or $upload.digest -ne $expected[$item.Name]) {
            throw "GitHub 附件校验失败，保留草稿。请核对 $($item.Name)"
        }
        Write-Host "GitHub 已验证 $($item.Name) $($upload.digest)"
    }
    $check = Invoke-ReleaseApi "releases/$id"
    if (!$check.draft -or $check.assets.Count -ne 2 -or $check.tag_name -cne $tag) {
        throw '草稿状态、标签或附件数量异常，停止公开发布'
    }
    foreach ($remote in $check.assets) {
        if (!$expected.ContainsKey($remote.name) -or $remote.digest -ne $expected[$remote.name]) {
            throw '草稿附件在发布前发生变化，已停止发布'
        }
    }
    Assert-ReleaseRefs
    $release = Invoke-ReleaseApi "releases/$id" 'PATCH' @{
        draft = $false; prerelease = $false; make_latest = 'true'; body = $Notes; name = "Ttg $Version"
    }
    if ($release.draft -or $release.tag_name -cne $tag) { throw '未确认发布结果，请检查 GitHub' }
    Write-Output $release.html_url
} finally {
    Pop-Location
}
