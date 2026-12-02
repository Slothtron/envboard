#!/usr/bin/env pwsh
#MISE description="以隔离状态目录拉起应用（默认 debug exe，一条 Start-Process）"
#MISE env={ RUSTUP_TOOLCHAIN = "1.98.0" }
#USAGE flag "--reset" help="启动前清空隔离状态目录"
#USAGE flag "--page <page>" help="harness 口径下直达页面" default="env" {
#USAGE   choices "env" "cert" "capture" "rules" "proxies"
#USAGE }
#USAGE arg "[kind]" help="exe 口径" default="debug" {
#USAGE   choices "debug" "release" "harness"
#USAGE }

$ErrorActionPreference = 'Stop'

$root = if ($env:MISE_PROJECT_ROOT) { $env:MISE_PROJECT_ROOT } else { (Get-Location).Path }
$kind = if ($env:usage_kind) { $env:usage_kind } else { 'debug' }

$exe = if ($kind -eq 'debug') {
    Join-Path $root 'target/debug/envboard-nsh.exe'
} else {
    Join-Path $root 'target/release/envboard-nsh.exe'
}
if (-not (Test-Path $exe)) {
    throw "exe 不存在：$exe（先跑 mise run build:release 或 build:harness）"
}

$state = Join-Path $root 'target/accept-state'
if ($env:usage_reset -eq 'true' -and (Test-Path $state)) {
    Remove-Item -Recurse -Force $state
}
New-Item -ItemType Directory -Force -Path $state | Out-Null
$env:ENVBOARD_STATE_DIR = $state

if ($kind -eq 'harness') {
    $env:NG_PAGE = $env:usage_page
}

$p = Start-Process -FilePath $exe -PassThru
Write-Host "已拉起 $exe（pid $($p.Id)），状态目录 $state"
