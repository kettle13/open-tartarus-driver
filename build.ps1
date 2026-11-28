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
#   tartarus_driver.exe, *.bat (always refreshed)
#   "Tartarus Driver.lnk" — starts tray mode minimized (no lingering console)
#   profiles\default.toml — created from config.example.toml ONLY when there
#   is no profile and no legacy config.toml yet (never overwrites your own
#   settings; key01/key02 = left/right auto-repeat, Hyper Shift disabled).
#   A legacy bin\config.toml is copied into profiles\ by the driver itself.
# The exe resolves profiles\ and logs\ relative to its own folder, so
# everything stays inside bin.
$bin = Join-Path $PSScriptRoot 'bin'
New-Item -ItemType Directory -Force $bin | Out-Null
$running = Get-Process tartarus_driver -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq (Join-Path $bin 'tartarus_driver.exe') }
if ($running) {
    throw "bin\tartarus_driver.exe is running (PID $($running.Id -join ', ')). Exit it (tray menu Exit / close the start.bat or configui.bat window) and run build.ps1 again."
}
Copy-Item (Join-Path $PSScriptRoot 'tartarus_driver\target\release\tartarus_driver.exe') $bin -Force
Copy-Item (Join-Path $PSScriptRoot 'bin-template\*.bat') $bin -Force

$lnk = Join-Path $bin 'Tartarus Driver.lnk'
$shell = New-Object -ComObject WScript.Shell
$sc = $shell.CreateShortcut($lnk)
$sc.TargetPath = Join-Path $bin 'tartarus_driver.exe'
$sc.Arguments = 'tray'
$sc.WorkingDirectory = $bin
$sc.WindowStyle = 7  # minimized: the console closes itself right away (FreeConsole)
$sc.Description = 'Tartarus Pro driver (tray)'
$sc.Save()

$profilesDir = Join-Path $bin 'profiles'
$hasProfiles = (Test-Path $profilesDir) -and (Get-ChildItem $profilesDir -Filter *.toml -ErrorAction SilentlyContinue)
$cfg = Join-Path $profilesDir 'default.toml'
if (-not $hasProfiles -and -not (Test-Path (Join-Path $bin 'config.toml'))) {
    New-Item -ItemType Directory -Force $profilesDir | Out-Null
    $text = Get-Content (Join-Path $PSScriptRoot 'config.example.toml') -Raw -Encoding UTF8
    $text = $text -replace '(?m)^key01 = "1"$', 'key01 = "MOUSE_LEFT_REPEAT"'
    $text = $text -replace '(?m)^key02 = "2"$', 'key02 = "MOUSE_RIGHT_REPEAT"'
    $text = $text -replace '(?m)^mode = "layer_switch"$', 'mode = "disabled"'
    [System.IO.File]::WriteAllText($cfg, $text, (New-Object System.Text.UTF8Encoding $false))
    Write-Host "Created $cfg (key01/key02 = left/right auto-repeat, Hyper Shift button disabled)"
}
Write-Host "Ready: $bin"
