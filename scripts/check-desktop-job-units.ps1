# The selected-extraction path requires its native helpers beside the host.
# Cargo may put a libtest executable in deps or a per-target build directory.
$ErrorActionPreference = 'Stop'
$core = Join-Path $PSScriptRoot '../qzip-rs/Cargo.toml'
$gui = Join-Path $PSScriptRoot '../qzip-gui/Cargo.toml'
$helpers = cargo build --locked --manifest-path $core --bins --message-format=json-render-diagnostics |
    ConvertFrom-Json | Where-Object executable
if ($LASTEXITCODE) { throw 'Building desktop job helpers failed' }
$tests = cargo test --locked --manifest-path $gui --bin obz-gui --no-run --message-format=json-render-diagnostics |
    ConvertFrom-Json | Where-Object executable
if ($LASTEXITCODE) { throw 'Building desktop job tests failed' }

$stage = [IO.Directory]::CreateTempSubdirectory('qing-desktop-tests-')
$files = @()
try {
    foreach ($target in 'obz', 'obz-worker', 'obz-gui') {
        $artifacts = @(@($helpers) + @($tests) | Where-Object { $_.target.name -ceq $target })
        if ($artifacts.Count -ne 1) { throw "Expected exactly one executable for $target" }
        $path = Join-Path $stage.FullName "$target.exe"
        [IO.File]::Copy($artifacts[0].executable, $path)
        $files += $path
    }
    $filters = @('associations::quick_menu::tests', 'associations::folder_menu::tests',
                 'associations::open_with::tests', 'associations::file_menu::tests',
                 'jobs::slots::tests', 'verification::tests', 'password_book::tests', 'updates::tests',
                 'mixed_compression_preserves_both_orders',
                 'shell_extraction_queue_retains_mode_destination_and_deduplicates')
    $runner = Join-Path $stage.FullName 'obz-gui.exe'
    $result = & $runner @filters --test-threads=1 2>&1
    $code = $LASTEXITCODE
    Write-Output $result
    if ($code) { throw "Desktop job tests failed with exit code $code" }
    foreach ($filter in $filters) {
        if (!($result -match ('^test .*' + [regex]::Escape($filter) + '.* \.\.\. ok$'))) {
            throw "Missing passing desktop test for $filter"
        }
    }
} finally {
    foreach ($path in $files) { [IO.File]::Delete($path) }
    $stage.Delete()
}
