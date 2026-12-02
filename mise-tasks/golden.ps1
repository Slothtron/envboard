#!/usr/bin/env pwsh
#MISE description="界面 golden 十张基线（Anode 座席 2560x1440@125%；--update 重拍）"
#MISE env={ RUSTUP_TOOLCHAIN = "1.98.0" }
#USAGE flag "--update" help="重拍基线（UPDATE_GOLDEN=1）"

$ErrorActionPreference = 'Stop'

$root = if ($env:MISE_PROJECT_ROOT) { $env:MISE_PROJECT_ROOT } else { (Get-Location).Path }
$tmp = Join-Path $root 'target/tmp-test'
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
$env:TMP = $tmp
$env:TEMP = $tmp

if ($env:usage_update -eq 'true') {
    $env:UPDATE_GOLDEN = '1'
} else {
    Remove-Item Env:\UPDATE_GOLDEN -ErrorAction SilentlyContinue
}

cargo test -p envboard-nsh --features harness --test golden --offline -- --ignored
if ($LASTEXITCODE -ne 0) {
    throw "golden 失败（exit $LASTEXITCODE）"
}
