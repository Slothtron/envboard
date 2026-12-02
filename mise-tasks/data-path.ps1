#!/usr/bin/env pwsh
#MISE description="数据面验收：真组合根 建→起→停→删 + 凭据三态 + 规则/代理闭环"
#MISE env={ RUSTUP_TOOLCHAIN = "1.98.0" }

$ErrorActionPreference = 'Stop'

$root = if ($env:MISE_PROJECT_ROOT) { $env:MISE_PROJECT_ROOT } else { (Get-Location).Path }
$tmp = Join-Path $root 'target/tmp-test'
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
$env:TMP = $tmp
$env:TEMP = $tmp

cargo test -p envboard-nsh --test data_path --offline
if ($LASTEXITCODE -ne 0) {
    throw "data_path 失败（exit $LASTEXITCODE）"
}
