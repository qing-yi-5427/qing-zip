[CmdletBinding()]
param(
    [ValidateSet('x86_64-pc-windows-msvc','aarch64-pc-windows-msvc')]
    [string]$Target = 'x86_64-pc-windows-msvc',
    [string]$TargetDirectory,
    [string]$CargoPath = 'cargo',
    [string]$PythonPath = 'python',
    [string]$NodePath = 'node',
    [switch]$RunTests
)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path $PSScriptRoot -Parent
if (-not $TargetDirectory) { $TargetDirectory = Join-Path $projectRoot 'target\hardened' }
if (-not [IO.Path]::IsPathRooted($TargetDirectory)) {
    $TargetDirectory = Join-Path $projectRoot $TargetDirectory
}
$TargetDirectory = [IO.Path]::GetFullPath($TargetDirectory)
$binaryDirectory = Join-Path $TargetDirectory "$Target\release"
$auditPath = Join-Path $binaryDirectory 'pe-security.json'

# These environment variables take precedence over target.rustflags even with
# --config. Reject ambiguous builds; do not change the host environment, process
# mitigation policy, certificate store or third-party runtime binaries.
foreach ($name in @('RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS')) {
    if (-not [string]::IsNullOrEmpty([Environment]::GetEnvironmentVariable($name))) {
        throw "$name overrides the hardened target configuration. Run this script from an environment without that override."
    }
}

$rustFlags = @(
    '-C', 'target-feature=+crt-static',
    '-C', 'control-flow-guard=yes',
    '-C', 'link-arg=/CETCOMPAT',
    '-C', 'link-arg=/DYNAMICBASE',
    '-C', 'link-arg=/HIGHENTROPYVA',
    '-C', 'link-arg=/NXCOMPAT'
)
$peMachine = '0x8664'
$shared = $Target -eq 'x86_64-pc-windows-msvc'
if ($Target -eq 'aarch64-pc-windows-msvc') {
    $peMachine = '0xaa64'
    # CET shadow stacks are an x86/x64 PE capability.
    $rustFlags = @('-C','target-feature=+crt-static','-C','control-flow-guard=yes','-C','link-arg=/DYNAMICBASE','-C','link-arg=/HIGHENTROPYVA','-C','link-arg=/NXCOMPAT')
}
$flagArray = ConvertTo-Json -InputObject $rustFlags -Compress
$configPath = Join-Path $TargetDirectory 'hardening-config.toml'
# Explicit --target keeps flags off host build scripts and proc macros. The
# separate output tree prevents accidentally packaging an ordinary build.
$commonArguments = @('--config', $configPath)
$targetArguments = @('--locked', '--target', $Target, '--target-dir', $TargetDirectory)

function Invoke-HardenedNative {
    param([string]$Command, [string[]]$Arguments, [string]$Failure)
    Get-Command $Command -ErrorAction Stop | Out-Null
    $savedPreference = $ErrorActionPreference
    try {
        # Windows PowerShell 5.1 turns redirected native stderr (including
        # cargo's normal progress messages) into ErrorRecords. Collect those
        # messages without treating them as build failures; use the exit code.
        $ErrorActionPreference = 'Continue'
        & $Command @Arguments 2>&1 | ForEach-Object { Write-Host ([string]$_) }
        $nativeExitCode = $LASTEXITCODE
    } finally { $ErrorActionPreference = $savedPreference }
    if ($nativeExitCode -ne 0) { throw "$Failure (exit $nativeExitCode)" }
}

Push-Location $projectRoot
try {
    # A real TOML file also avoids Windows PowerShell 5.1 stripping embedded
    # quotes when an inline array is passed to a native cargo.exe command.
    [IO.Directory]::CreateDirectory($TargetDirectory) | Out-Null
    $config = "[target.$Target]`nrustflags=$flagArray`n"
    if ($shared) {
        $config += Get-Content -LiteralPath (Join-Path $PSScriptRoot 'x64-release.toml') -Raw
    }
    [IO.File]::WriteAllText($configPath, $config, [Text.UTF8Encoding]::new($false))
    foreach ($manifest in @('qzip-rs/Cargo.toml', 'qzip-gui/Cargo.toml')) {
        $release = @('build', '--release', '--bins')
        if ($shared) {
            $release += @('--features', 'shared-app')
            if ($manifest -eq 'qzip-gui/Cargo.toml') { $release += '--lib' }
        }
        Invoke-HardenedNative -Command $CargoPath -Arguments ($commonArguments + $release + $targetArguments + @('--manifest-path', $manifest)) -Failure "Hardened build failed: $manifest"
    }
    if ($RunTests) {
        $frontendTests = @(Get-ChildItem -LiteralPath (Join-Path $projectRoot 'qzip-gui/tests') -Filter '*.cjs' -File | Sort-Object Name | ForEach-Object FullName)
        if (!$frontendTests.Count) { throw 'Frontend test files are missing' }
        Invoke-HardenedNative -Command $NodePath -Arguments (@('--test') + $frontendTests) -Failure 'Frontend tests failed'
        # Worker lifecycle tests must execute this build's helper, never a stale
        # adjacent executable left by an earlier test run.
        Invoke-HardenedNative -Command $CargoPath -Arguments ($commonArguments + @('build', '--bins') + $targetArguments + @('--manifest-path', 'qzip-rs/Cargo.toml')) -Failure 'Debug worker build failed'
        $debugDirectory = Join-Path $TargetDirectory "$Target/debug"
        $testDirectory = Join-Path $debugDirectory 'deps'
        foreach ($name in @('obz.exe', 'obz-worker.exe')) {
            $source = Join-Path $debugDirectory $name
            $destination = Join-Path $testDirectory $name
            if (!(Test-Path -LiteralPath $destination) -or (Get-FileHash -LiteralPath $source).Hash -ne (Get-FileHash -LiteralPath $destination).Hash) {
                Copy-Item -LiteralPath $source -Destination $destination -Force
            }
        }
        foreach ($manifest in @('qzip-rs/Cargo.toml', 'qzip-gui/Cargo.toml')) {
            Invoke-HardenedNative -Command $CargoPath -Arguments ($commonArguments + @('test') + $targetArguments + @('--manifest-path', $manifest)) -Failure "Hardened tests failed: $manifest"
        }
    }
    $corePath = Join-Path $binaryDirectory 'obz.exe'
    $workerPath = Join-Path $binaryDirectory 'obz-worker.exe'
    $guiPath = Join-Path $binaryDirectory 'obz-gui.exe'
    $images = @($corePath, $workerPath, $guiPath)
    if ($shared) { $images += Join-Path $binaryDirectory 'qing_zip_app.dll' }
    $audit = @((Join-Path $PSScriptRoot 'audit_pe_security.py'), '--require-hardened', '--expect-machine', $peMachine, '--output', $auditPath)
    Invoke-HardenedNative -Command $PythonPath -Arguments ($audit + $images) -Failure 'Authored PE mitigation gate failed'
    # Build evidence does not assert identical coverage for prebuilt dependencies
    # or active hardware enforcement on the current computer.
    $receiptPath = Join-Path $binaryDirectory 'hardened-build.json'
    $receipt = [ordered]@{
        target = $Target
        binary_directory = $binaryDirectory
        rustflags = $rustFlags
        config = $configPath
        audit = $auditPath
        tests_run = [bool]$RunTests
        frontend_tests_run = [bool]$RunTests
        binaries = @($images | ForEach-Object {
            [ordered]@{ name = [IO.Path]::GetFileName($_); sha256 = (Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash.ToLowerInvariant() }
        })
        coverage = 'All authored release images including the shared app when present. The audit covers PE metadata only.'
    }
    $receipt | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $receiptPath -Encoding UTF8
    [pscustomobject]@{
        Target = $Target
        TargetDirectory = $TargetDirectory
        BinaryDirectory = $binaryDirectory
        AuditPath = $auditPath
        ReceiptPath = $receiptPath
    }
} finally { Pop-Location }
