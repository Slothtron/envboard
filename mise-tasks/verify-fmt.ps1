#!/usr/bin/env pwsh
#MISE description="格式检查"

cargo fmt --all --check
if ($LASTEXITCODE -ne 0) {
    throw "fmt 失败（exit $LASTEXITCODE）"
}
