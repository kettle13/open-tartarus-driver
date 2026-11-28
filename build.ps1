# Local build helper (fork addition).
#
# Uses `cargo` from PATH if available. Otherwise looks for a rustup install
# whose RUSTUP_HOME/CARGO_HOME live under $env:TARTARUS_RUST_ROOT (default
# G:\Tools\rust, i.e. G:\Tools\rust\rustup and G:\Tools\rust\cargo).
#
#   .\build.ps1            # release build + tests
#   .\build.ps1 -NoTest    # release build only
# Output: tartarus_driver\target\release\tartarus_driver.exe
param([switch]$NoTest)
$ErrorActionPreference = 'Stop'

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    $root = if ($env:TARTARUS_RUST_ROOT) { $env:TARTARUS_RUST_ROOT } else { 'G:\Tools\rust' }
    $cargoBin = Join-Path $root 'cargo\bin'
    if (-not (Test-Path (Join-Path $cargoBin 'cargo.exe'))) {
        throw "cargo not found on PATH or in $cargoBin. Install Rust (rustup) or set TARTARUS_RUST_ROOT."
    }
    $env:RUSTUP_HOME = Join-Path $root 'rustup'
    $env:CARGO_HOME = Join-Path $root 'cargo'
    $env:PATH = "$cargoBin;$env:PATH"
}

Push-Location (Join-Path $PSScriptRoot 'tartarus_driver')
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
    if (-not $NoTest) {
        cargo test
        if ($LASTEXITCODE -ne 0) { throw "cargo test failed ($LASTEXITCODE)" }
    }
    Write-Host "Built: $(Resolve-Path target\release\tartarus_driver.exe)"
} finally {
    Pop-Location
}
