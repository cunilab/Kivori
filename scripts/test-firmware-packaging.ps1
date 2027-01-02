# Hardware-free wrapper contract. bun/cargo are mocked functions; no actual build or installer runs.
$ErrorActionPreference = 'Stop'
$solmarinTestRoot = Join-Path ([IO.Path]::GetTempPath()) ('solmarin packaging test ' + [guid]::NewGuid().ToString('N'))
$solmarinWrapper = Join-Path $PSScriptRoot 'build-desktop-firmware.ps1'
$solmarinSavedTemp = $env:TEMP
$solmarinSavedTmp = $env:TMP
$solmarinSavedPath = $env:SOLMARIN_FIRMWARE_PATH
$solmarinSavedManifest = $env:SOLMARIN_FIRMWARE_MANIFEST
$solmarinSavedTarget = $env:CARGO_TARGET_DIR
function global:Assert-Solmarin($condition, $message) { if (-not $condition) { throw $message } }
function global:bun {
    $global:solmarinTestCalls += 'bun'
    Assert-Solmarin ($null -eq $env:SOLMARIN_FIRMWARE_PATH) 'Legacy firmware input reached set builder.'
    Assert-Solmarin ($args[0] -like '*build-firmware-set.mjs') 'Wrong firmware builder.'
    $index = [array]::IndexOf([object[]]$args, '--manifest-out')
    Assert-Solmarin ($index -ge 0) 'Missing manifest output argument.'
    $global:solmarinTestManifest = $args[$index + 1]
    Set-Content -LiteralPath $global:solmarinTestManifest -Value '[]'
    $global:LASTEXITCODE = 0
    switch ($global:solmarinTestMode) {
        'helper-failure' { $global:LASTEXITCODE = 2; $global:solmarinTestManifest; return }
        'empty-output' { return }
        'multiple-lines' { $global:solmarinTestManifest; $global:solmarinTestManifest; return }
        'missing-file' { Join-Path (Split-Path $global:solmarinTestManifest) 'missing.json'; return }
        'relative-file' { 'relative.json'; return }
        default { $global:solmarinTestManifest }
    }
}
function global:cargo {
    $global:solmarinTestCalls += 'cargo'
    Assert-Solmarin ($null -eq $env:SOLMARIN_FIRMWARE_PATH) 'Legacy firmware input reached cargo.'
    Assert-Solmarin ($env:SOLMARIN_FIRMWARE_MANIFEST -eq $global:solmarinTestManifest) 'Wrong manifest reached cargo.'
    Assert-Solmarin (Test-Path -LiteralPath $env:SOLMARIN_FIRMWARE_MANIFEST -PathType Leaf) 'Manifest disappeared before cargo.'
    Assert-Solmarin ([IO.Path]::IsPathRooted($env:CARGO_TARGET_DIR)) 'Desktop target directory must be absolute.'
    $expected = if ($global:solmarinTestMode -eq 'debug') { 'build --locked -p solmarin-desktop' } else { 'build --locked -p solmarin-desktop --release --no-default-features' }
    Assert-Solmarin (($args -join ' ') -eq $expected) 'Desktop build flags changed.'
    $global:LASTEXITCODE = if ($global:solmarinTestMode -eq 'cargo-failure') { 3 } else { 0 }
}
try {
    New-Item -ItemType Directory -Path $solmarinTestRoot | Out-Null
    $env:TEMP = $solmarinTestRoot
    $env:TMP = $solmarinTestRoot
    foreach ($mode in @('success', 'debug', 'helper-failure', 'empty-output', 'multiple-lines', 'missing-file', 'relative-file', 'cargo-failure')) {
        $env:SOLMARIN_FIRMWARE_PATH = 'previous image'
        $env:SOLMARIN_FIRMWARE_MANIFEST = 'previous manifest'
        $env:CARGO_TARGET_DIR = 'previous target'
        $global:solmarinTestMode = $mode
        $global:solmarinTestCalls = @()
        $global:solmarinTestManifest = $null
        $failed = $false
        $failureMessage = ''
        $before = (Get-Location).Path
        try { & $solmarinWrapper -Release:($mode -ne 'debug') } catch { $failed = $true; $failureMessage = $_.Exception.Message }
        Assert-Solmarin ($failed -eq ($mode -notin @('success', 'debug'))) "Unexpected result: $mode"
        if ($failed) {
            $expectedFailure = switch ($mode) {
                'helper-failure' { 'Catalog firmware set build failed.' }
                'cargo-failure' { 'Desktop build failed.' }
                default { 'Firmware builder must return exactly one existing absolute manifest path.' }
            }
            Assert-Solmarin ($failureMessage -eq $expectedFailure) "Unexpected failure in ${mode}: $failureMessage"
        }
        $expectedCalls = if ($mode -in @('success', 'debug', 'cargo-failure')) { 'bun,cargo' } else { 'bun' }
        Assert-Solmarin (($global:solmarinTestCalls -join ',') -eq $expectedCalls) "Wrong calls: $mode"
        Assert-Solmarin ($env:SOLMARIN_FIRMWARE_PATH -eq 'previous image') "Legacy env not restored: $mode"
        Assert-Solmarin ($env:SOLMARIN_FIRMWARE_MANIFEST -eq 'previous manifest') "Manifest env not restored: $mode"
        Assert-Solmarin ($env:CARGO_TARGET_DIR -eq 'previous target') "Target env not restored: $mode"
        Assert-Solmarin ((Get-Location).Path -eq $before) "Working directory not restored: $mode"
        Assert-Solmarin (-not (Test-Path -LiteralPath (Split-Path $global:solmarinTestManifest))) "Staging directory not removed: $mode"
        Write-Host "PASS packaging wrapper: $mode"
    }
    # GitHub's pwsh wrapper forwards the last native exit code.
    $global:LASTEXITCODE = 0
} finally {
    $env:TEMP = $solmarinSavedTemp
    $env:TMP = $solmarinSavedTmp
    $env:SOLMARIN_FIRMWARE_PATH = $solmarinSavedPath
    $env:SOLMARIN_FIRMWARE_MANIFEST = $solmarinSavedManifest
    $env:CARGO_TARGET_DIR = $solmarinSavedTarget
    Remove-Item Function:\bun, Function:\cargo, Function:\Assert-Solmarin -ErrorAction SilentlyContinue
    Remove-Variable solmarinTestMode, solmarinTestCalls, solmarinTestManifest -Scope Global -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath $solmarinTestRoot) { Remove-Item -LiteralPath $solmarinTestRoot -Recurse -Force }
}
