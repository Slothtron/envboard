#!/usr/bin/env pwsh
#MISE description="构建发布物（默认特征，target/release/envboard-nsh.exe）"
#MISE env={ RUSTUP_TOOLCHAIN = "1.98.0" }

$ErrorActionPreference = 'Stop'

cargo build -p envboard-nsh --release --locked --offline
if ($LASTEXITCODE -ne 0) {
    throw "release 构建失败（exit $LASTEXITCODE）"
}
