#!/usr/bin/env pwsh
#MISE description="10k 列表性能：座席内调用工作区 g3.ps1（首窗/内存/滚动）"
#USAGE flag "--exe <exe>" help="被测 exe（默认 target/release/envboard-nsh.exe，须 --features harness）"
#USAGE flag "--rows <n>" help="行数" default="10000"
#USAGE flag "--tag <tag>" help="产物标签" default="g3"
#USAGE flag "--page <page>" help="起始页面"

$ErrorActionPreference = 'Stop'

$root = if ($env:MISE_PROJECT_ROOT) { $env:MISE_PROJECT_ROOT } else { (Get-Location).Path }
$exe = if ($env:usage_exe) { $env:usage_exe } else { Join-Path $root 'target/release/envboard-nsh.exe' }
$script = Join-Path $root '../../tools/envboard-p3-check/g3.ps1'
if (-not (Test-Path $script)) {
    throw "找不到验收脚本：$script（验收脚本在工作区 tools/envboard-p3-check/，不进仓库）"
}

$scriptArgs = @('-Exe', $exe, '-Rows', $env:usage_rows, '-Tag', $env:usage_tag)
if ($env:usage_page) { $scriptArgs += @('-Page', $env:usage_page) }

pwsh -File $script @scriptArgs
if ($LASTEXITCODE -ne 0) {
    throw "G3 测量失败（exit $LASTEXITCODE）"
}
