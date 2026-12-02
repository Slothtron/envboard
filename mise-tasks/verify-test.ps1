#!/usr/bin/env pwsh
#MISE description="全 workspace 测试"

cargo test --workspace --locked --offline
if ($LASTEXITCODE -ne 0) {
    throw "test 失败（exit $LASTEXITCODE）"
}
