#!/usr/bin/env pwsh
#MISE description="中文 IME 冒烟：座席内调用工作区 ime9.ps1（UIA 读输入框，不靠 OCR）"
#USAGE flag "--exe <exe>" help="被测 exe（默认 target/release/envboard-nsh.exe）"
#USAGE flag "--winspace" help="先 Win+Space 切键盘布局"
#USAGE flag "--click-x <n>" help="输入框 X 坐标（默认 0，脚本内 UIA 定位）"
#USAGE flag "--click-y <n>" help="输入框 Y 坐标（默认 0，脚本内 UIA 定位）"

$ErrorActionPreference = 'Stop'

$root = if ($env:MISE_PROJECT_ROOT) { $env:MISE_PROJECT_ROOT } else { (Get-Location).Path }
$exe = if ($env:usage_exe) { $env:usage_exe } else { Join-Path $root 'target/release/envboard-nsh.exe' }
$script = Join-Path $root '../../tools/envboard-p3-check/ime9.ps1'
if (-not (Test-Path $script)) {
    throw "找不到验收脚本：$script（验收脚本在工作区 tools/envboard-p3-check/，不进仓库）"
}

$scriptArgs = @('-Exe', $exe)
if ($env:usage_winspace -eq 'true') { $scriptArgs += '-WinSpace' }
if ($env:usage_click_x) { $scriptArgs += @('-ClickX', $env:usage_click_x) }
if ($env:usage_click_y) { $scriptArgs += @('-ClickY', $env:usage_click_y) }

pwsh -File $script @scriptArgs
if ($LASTEXITCODE -ne 0) {
    throw "IME 走查失败（exit $LASTEXITCODE）"
}
