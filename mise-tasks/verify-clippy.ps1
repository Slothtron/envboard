#!/usr/bin/env pwsh
#MISE description="lint（-D warnings）"

cargo clippy --workspace --all-targets --offline -- -D warnings
if ($LASTEXITCODE -ne 0) {
    throw "clippy 失败（exit $LASTEXITCODE）"
}
