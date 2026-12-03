param(
    [switch]$SkipFrontend
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'Use-Rust.ps1')
Push-Location (Split-Path -Parent $PSScriptRoot)
$prevRequireColorEditor = $env:LP_REQUIRE_COLOR_EDITOR
$hadRequireColorEditor = Test-Path Env:LP_REQUIRE_COLOR_EDITOR
try {
    if (-not $SkipFrontend -and (Test-Path -LiteralPath 'frontend/color-editor/package.json')) {
        if (-not (Get-Command pnpm -ErrorAction SilentlyContinue)) {
            throw '未找到 pnpm，请安装 pnpm 并加入 PATH，或使用 -SkipFrontend 跳过彩色编辑器检查'
        }
        if (-not (Get-Command node -ErrorAction SilentlyContinue)) {
            throw '未找到 node，请安装 Node.js 并加入 PATH，或使用 -SkipFrontend 跳过彩色编辑器检查'
        }
        pnpm --dir frontend/color-editor install --frozen-lockfile --ignore-scripts
        if ($LASTEXITCODE -ne 0) { throw '彩色编辑器依赖安装未通过' }
        node scripts/check-color-editor-deps.mjs
        if ($LASTEXITCODE -ne 0) { throw '彩色编辑器依赖方向与行数检查未通过' }
        pnpm --dir frontend/color-editor exec tsc --noEmit
        if ($LASTEXITCODE -ne 0) { throw '彩色编辑器类型检查未通过' }
        pnpm --dir frontend/color-editor exec biome check src
        if ($LASTEXITCODE -ne 0) { throw '彩色编辑器代码检查未通过' }
        pnpm --dir frontend/color-editor exec vitest run
        if ($LASTEXITCODE -ne 0) { throw '彩色编辑器单元测试未通过' }
        pnpm --dir frontend/color-editor run build
        if ($LASTEXITCODE -ne 0) { throw '彩色编辑器生产构建未通过' }
        if (-not $env:LP_REQUIRE_COLOR_EDITOR) {
            $env:LP_REQUIRE_COLOR_EDITOR = '1'
        }
    }
    cargo fmt --check
    if ($LASTEXITCODE -ne 0) { throw 'cargo fmt未通过' }
    cargo clippy --locked --workspace --all-targets -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw 'cargo clippy未通过' }
    cargo test --locked --workspace
    if ($LASTEXITCODE -ne 0) { throw 'cargo test未通过' }
    Get-ChildItem -LiteralPath web -Filter '*.js' | ForEach-Object {
        node --check $_.FullName
        if ($LASTEXITCODE -ne 0) { throw "JavaScript语法检查未通过：$($_.Name)" }
    }
    Get-ChildItem -LiteralPath tests -Filter '*.test.mjs' | ForEach-Object {
        node --test $_.FullName
        if ($LASTEXITCODE -ne 0) { throw "前端回归测试未通过：$($_.Name)" }
    }
    git diff --check
    if ($LASTEXITCODE -ne 0) { throw 'Git diff格式检查未通过' }
    Get-ChildItem -LiteralPath build.rs,src,crates,web,tests -Recurse -File | Where-Object Extension -In '.rs','.js','.mjs' | ForEach-Object {
        if ((Get-Content -LiteralPath $_.FullName).Count -gt 800) { throw "代码文件超过800行：$($_.FullName)" }
    }
} finally {
    if ($hadRequireColorEditor) {
        $env:LP_REQUIRE_COLOR_EDITOR = $prevRequireColorEditor
    } else {
        Remove-Item Env:LP_REQUIRE_COLOR_EDITOR -ErrorAction SilentlyContinue
    }
    Pop-Location
}
