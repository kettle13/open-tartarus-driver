# Local build helper (fork addition).
#
# Uses `cargo` from PATH if available. Otherwise looks for a rustup install
# whose RUSTUP_HOME/CARGO_HOME live under $env:TARTARUS_RUST_ROOT (default
# G:\Tools\rust, i.e. G:\Tools\rust\rustup and G:\Tools\rust\cargo).
#
#   .\build.ps1            # release build + tests
#   .\build.ps1 -NoTest    # release build only
# Output: .\bin (exe + start/configui bats + config.toml; see the end of this script)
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
} finally {
    Pop-Location
}

# Stage a ready-to-run folder at .\bin (gitignored):
#   tartarus_driver.exe, start.bat, start-tray.bat, configui.bat (always refreshed)
#   config.toml (created from config.example.toml ONLY if missing — never
#   overwrites your own settings; key01/key02 start as left/right auto-repeat)
# The exe resolves config.toml and logs\ relative to its own folder, so
# everything stays inside bin.
$bin = Join-Path $PSScriptRoot 'bin'
New-Item -ItemType Directory -Force $bin | Out-Null
Copy-Item (Join-Path $PSScriptRoot 'tartarus_driver\target\release\tartarus_driver.exe') $bin -Force
Copy-Item (Join-Path $PSScriptRoot 'bin-template\*.bat') $bin -Force
$cfg = Join-Path $bin 'config.toml'
if (-not (Test-Path $cfg)) {
    $text = Get-Content (Join-Path $PSScriptRoot 'config.example.toml') -Raw -Encoding UTF8
    $text = $text -replace '(?m)^key01 = "1"$', 'key01 = "MOUSE_LEFT_REPEAT"'
    $text = $text -replace '(?m)^key02 = "2"$', 'key02 = "MOUSE_RIGHT_REPEAT"'
    $text = $text -replace '(?m)^mode = "layer_switch"$', 'mode = "disabled"'
    [System.IO.File]::WriteAllText($cfg, $text, (New-Object System.Text.UTF8Encoding $false))
    Write-Host "Created $cfg (key01/key02 = left/right auto-repeat, Hyper Shift button disabled)"
}
Write-Host "Ready: $bin"
