param([switch]$InstallTarget, [switch]$SkipTypescript)

$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$packageRoot = Join-Path $repoRoot 'packages/latech-math'
$installedTargets = & rustup target list --installed
if ($LASTEXITCODE -ne 0) { throw 'Could not inspect installed Rust targets.' }
if ($installedTargets -notcontains 'wasm32-unknown-unknown') {
    if (-not $InstallTarget) { throw 'Run rustup target add wasm32-unknown-unknown, or rerun this script with -InstallTarget.' }
    & rustup target add wasm32-unknown-unknown
    if ($LASTEXITCODE -ne 0) { throw 'Could not install the WASM target.' }
}

Push-Location -LiteralPath $repoRoot
try {
    & cargo build -p latech-wasm --release --target wasm32-unknown-unknown --locked
    if ($LASTEXITCODE -ne 0) { throw 'Rust WASM build failed.' }
    $metadataJson = & cargo metadata --no-deps --format-version 1 --locked
    if ($LASTEXITCODE -ne 0) { throw 'Could not locate the Cargo target directory.' }
    $metadata = $metadataJson | ConvertFrom-Json
    $wasmPath = Join-Path $metadata.target_directory 'wasm32-unknown-unknown/release/latech_wasm.wasm'
    $destination = Join-Path $packageRoot 'latech_wasm.wasm'
    Copy-Item -LiteralPath $wasmPath -Destination $destination -Force
    if (-not $SkipTypescript) {
        Push-Location -LiteralPath $packageRoot
        try {
            if (Test-Path -LiteralPath 'node_modules/.bin/tsc.cmd') {
                & './node_modules/.bin/tsc.cmd' -p tsconfig.json
            } else {
                & tsc -p tsconfig.json
            }
            if ($LASTEXITCODE -ne 0) { throw 'TypeScript build failed.' }
        } finally { Pop-Location }
    }
    Write-Output "Built $destination ($((Get-Item -LiteralPath $destination).Length) bytes)"
} finally { Pop-Location }
