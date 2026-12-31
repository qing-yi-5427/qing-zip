# Run the ZIP verification test with the real helper, even when Cargo places
# the libtest binary outside debug/deps. Do not change production DLL lookup.
$ErrorActionPreference = 'Stop'
$manifest = Join-Path $PSScriptRoot '../qzip-rs/Cargo.toml'
$programs = cargo build --locked --manifest-path $manifest --bins --message-format=json-render-diagnostics |
    ConvertFrom-Json | Where-Object executable
if ($LASTEXITCODE) { throw 'Building recovery helpers failed' }
$tests = cargo test --locked --manifest-path $manifest --lib --no-run --message-format=json-render-diagnostics |
    ConvertFrom-Json | Where-Object executable
if ($LASTEXITCODE) { throw 'Building recovery tests failed' }

# Use only the three executable artifacts reported by these Cargo invocations.
# The original test process and the helper resolve the workspace runtime in debug.
$stage = [IO.Directory]::CreateTempSubdirectory('qing-recovery-tests-')
$files = @()
try {
    foreach ($target in 'qzip', 'qzip-worker', 'qzip_core') {
        $match = @(@($programs) + @($tests) | Where-Object { $_.target.name -ceq $target })
        if ($match.Count -ne 1) { throw "Expected one built executable for $target" }
        $path = Join-Path $stage.FullName "$target.exe"
        [IO.File]::Copy($match[0].executable, $path)
        $files += $path
    }
    $runner = Join-Path $stage.FullName 'qzip_core.exe'
    $filters = @('recovery_files::', 'batch_plan_tests::', 'zip_projection::',
                 'rar_family::', 'volume_set::', 'zip_names::', 'zip_items_reuse_only')
    $result = & $runner @filters --test-threads=1 --nocapture 2>&1
    $code = $LASTEXITCODE
    Write-Output $result
    if ($code -or !($result -match 'zip_items_reuse_only_pinned_full_verification \.\.\. ok')) {
        throw 'Expected a passing full verification and invalidation test'
    }
} finally {
    foreach ($path in $files) { [IO.File]::Delete($path) }
    $stage.Delete()
}
