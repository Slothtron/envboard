#!/usr/bin/env pwsh
#MISE description="rustdoc 构建（契约住在 crate 文档里，文档必须能编译）"

cargo doc --workspace --no-deps --locked --offline
if ($LASTEXITCODE -ne 0) {
    throw "doc 失败（exit $LASTEXITCODE）"
}
