#!/usr/bin/env pwsh
#MISE description="Rust 层：fmt / clippy / check / build / test / doc"
#MISE depends=["verify-fmt", "verify-clippy", "verify-check", "verify-build", "verify-test", "verify-doc"]

Write-Host "Rust 层验证通过"
