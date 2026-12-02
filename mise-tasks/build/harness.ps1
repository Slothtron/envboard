#!/usr/bin/env pwsh
#MISE description="构建 harness exe（golden / IME / G3 测试口径，发布物不读 NG_*）"
#MISE env={ RUSTUP_TOOLCHAIN = "1.98.0" }

$ErrorActionPreference = 'Stop'

cargo build -p envboard-nsh --release --features harness --locked --offline
if ($LASTEXITCODE -ne 0) {
    throw "harness 构建失败（exit $LASTEXITCODE）"
}
