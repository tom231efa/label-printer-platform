$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'Use-Rust.ps1')
& (Join-Path $PSScriptRoot 'Initialize-Local.ps1')
$projectRoot = Split-Path -Parent $PSScriptRoot
$env:LP_ADMIN_TOKEN_FILE = Join-Path $projectRoot '.secrets/admin-token'
$env:LP_DATABASE = Join-Path $projectRoot 'work/platform.db'
if (-not $env:LP_LISTEN) { $env:LP_LISTEN = '127.0.0.1:8080' }
Push-Location $projectRoot
try {
    cargo run --locked
    if ($LASTEXITCODE -ne 0) { throw "服务退出：$LASTEXITCODE" }
} finally { Pop-Location }
