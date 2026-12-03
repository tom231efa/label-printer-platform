$ErrorActionPreference = 'Stop'
if ($env:LP_RUST_TOOLCHAIN_ROOT) {
    if (-not $env:CARGO_HOME) { $env:CARGO_HOME = Join-Path $env:LP_RUST_TOOLCHAIN_ROOT 'cargo' }
    if (-not $env:RUSTUP_HOME) { $env:RUSTUP_HOME = Join-Path $env:LP_RUST_TOOLCHAIN_ROOT 'rustup' }
}
if ($env:CARGO_HOME) {
    $cargoBin = Join-Path $env:CARGO_HOME 'bin'
    if ((Test-Path -LiteralPath (Join-Path $cargoBin 'cargo.exe')) -and ($env:PATH -notlike "$cargoBin;*")) {
        $env:PATH = "$cargoBin;$env:PATH"
    }
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw '找不到 cargo。请将官方 Rust 工具链加入 PATH，或设置环境变量 CARGO_HOME（及可选 RUSTUP_HOME / LP_RUST_TOOLCHAIN_ROOT）。'
}
