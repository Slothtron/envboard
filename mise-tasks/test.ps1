#!/usr/bin/env pwsh
#MISE description="Rust 全量测试（参数透传给 cargo）"

cargo test @args
if ($LASTEXITCODE -ne 0) {
    throw "test 失败（exit $LASTEXITCODE）"
}
