#!/usr/bin/env pwsh
#MISE description="全 workspace 构建"

cargo build --workspace --locked --offline
if ($LASTEXITCODE -ne 0) {
    throw "build 失败（exit $LASTEXITCODE）"
}
