#!/usr/bin/env pwsh
#MISE description="全目标编译检查"

cargo check --workspace --all-targets --locked --offline
if ($LASTEXITCODE -ne 0) {
    throw "check 失败（exit $LASTEXITCODE）"
}
