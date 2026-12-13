#!/usr/bin/env pwsh
#MISE description="契约层：94 个 fixture 的形状与消费"

cargo test -p envboard-contract-tests --locked --offline
if ($LASTEXITCODE -ne 0) {
    throw "contract 失败（exit $LASTEXITCODE）"
}
