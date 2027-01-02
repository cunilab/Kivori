# Builds the complete catalog firmware set and embeds it in the desktop binary. Never flashes.
[CmdletBinding()]
param([switch]$Release)

$ErrorActionPreference = 'Stop'
$solmarinRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$solmarinPreviousFirmware = $env:SOLMARIN_FIRMWARE_PATH
$solmarinPreviousManifest = $env:SOLMARIN_FIRMWARE_MANIFEST
$solmarinPreviousTarget = $env:CARGO_TARGET_DIR
$solmarinStaging = Join-Path ([System.IO.Path]::GetTempPath()) ('solmarin-firmware-' + [guid]::NewGuid().ToString('N'))
try {
    New-Item -ItemType Directory -Path $solmarinStaging | Out-Null
    $env:SOLMARIN_FIRMWARE_PATH = $null
    $solmarinManifest = & bun (Join-Path $solmarinRoot 'scripts/build-firmware-set.mjs') `
        --out-dir (Join-Path $solmarinStaging 'images') --manifest-out (Join-Path $solmarinStaging 'manifest.json')
    if ($LASTEXITCODE -ne 0) { throw 'Catalog firmware set build failed.' }
    if (@($solmarinManifest).Count -ne 1 -or [string]::IsNullOrWhiteSpace($solmarinManifest) -or
        -not [System.IO.Path]::IsPathRooted($solmarinManifest) -or
        -not (Test-Path -LiteralPath $solmarinManifest -PathType Leaf)) {
        throw 'Firmware builder must return exactly one existing absolute manifest path.'
    }
    $env:SOLMARIN_FIRMWARE_MANIFEST = $solmarinManifest
    $env:CARGO_TARGET_DIR = Join-Path $solmarinRoot 'target'
    Push-Location $solmarinRoot
    try {
        $solmarinBuildArgs = @('build', '--locked', '-p', 'solmarin-desktop')
        if ($Release) { $solmarinBuildArgs += @('--release', '--no-default-features') }
        & cargo @solmarinBuildArgs
        if ($LASTEXITCODE -ne 0) { throw 'Desktop build failed.' }
    } finally { Pop-Location }
    Write-Host 'Desktop built with the complete catalog firmware set. No device was flashed.'
} finally {
    $env:SOLMARIN_FIRMWARE_PATH = $solmarinPreviousFirmware
    $env:SOLMARIN_FIRMWARE_MANIFEST = $solmarinPreviousManifest
    $env:CARGO_TARGET_DIR = $solmarinPreviousTarget
    if (Test-Path -LiteralPath $solmarinStaging) { Remove-Item -LiteralPath $solmarinStaging -Recurse -Force }
}
