#!/usr/bin/env pwsh
#MISE description="实机：引擎管理器（真 openssl/curl、真端口）"

cargo test --locked --offline -p envboard-engine --test live_manager -- --ignored --nocapture
if ($LASTEXITCODE -ne 0) {
    throw "live-manager 失败（exit $LASTEXITCODE）"
}
