#!/usr/bin/env pwsh
#MISE description="开发运行（NSH 壳，真宿主；RUST_LOG=info 看装配日志）"

cargo run -p envboard-nsh
if ($LASTEXITCODE -ne 0) {
    throw "dev 运行失败（exit $LASTEXITCODE）"
}
