# Builds YumeMiru.exe and puts it into this folder, next to Setup.cmd. With -Test it runs the tests instead.
param(
    [switch]$Test,
    # Another folder for YumeMiru.exe.
    [string]$To = $PSScriptRoot
)
$ErrorActionPreference = 'Stop'
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { throw 'Rust is missing. Get it from https://rustup.rs and open a new window.' }
Push-Location $PSScriptRoot
try {
    if ($Test) { cargo test --release --workspace; exit $LASTEXITCODE }
    # Messages about mistakes in the code name its files. They don't need to tell where those were on this PC.
    $crates = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $crates = [IO.Path]::GetFullPath($crates)
    # In three quotes, because a folder's name can have one in it.
    $flags = "target.x86_64-pc-windows-msvc.rustflags=['''--remap-path-prefix=$crates=cargo''','''--remap-path-prefix=$PSScriptRoot=yumemiru''']"
    cargo build --release --package yumemiru --config $flags
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot 'target' }
    Copy-Item -LiteralPath (Join-Path $target 'release\yumemiru.exe') -Destination (Join-Path $To 'YumeMiru.exe') -Force
    "Built $(Join-Path $To 'YumeMiru.exe')"
} finally { Pop-Location }
