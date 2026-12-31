#Requires -Version 7.3
# Run the reviewed subset only. Registry/association changes, stream writes,
# transactions, hard links, junctions and other boundary fixtures need isolation.
[CmdletBinding()]
param(
    [ValidateRange(1,64)][int]$Jobs=4,
    [ValidatePattern('^[a-z0-9_]+(?:::[a-z0-9_]+)*$')][string]$Prefix,
    [switch]$MenuReview,
    [string]$TargetDirectory
)

$ErrorActionPreference = 'Stop'
$project = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$target = if ($TargetDirectory) {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($TargetDirectory)
} else {
    Join-Path $project 'target'
}
$names = @(Get-Content -LiteralPath (Join-Path $PSScriptRoot 'native-safe.txt'))
if (!$names.Count -or ($names | Where-Object { $_ -cnotmatch '^[a-z0-9_]+(?:::[a-z0-9_]+)+$' })) {
    throw 'Invalid native test selection'
}
if (($names | Sort-Object -Unique).Count -ne $names.Count) { throw 'Duplicate test names' }
if ($MenuReview) {
    # No COM server, helper executables, registry access or actual shell integration.
    $names = @($names | Where-Object {
        $_.StartsWith('associations::simulated::', [StringComparison]::Ordinal) -or
        $_.StartsWith('instance::tests::', [StringComparison]::Ordinal) -or
        $_ -cin @(
            'associations::quick_menu::tests::only_explicit_quick_preference_allows_recycling'
            'associations::settings::tests::installer_open_switch_never_accepts_an_executable_or_extra_argument'
            'associations::settings::tests::supported_formats_and_common_subset_are_static_and_unique'
            'shell_compress::tests::ordinary_shell_command_accepts_whole_groups_and_rejects_overflow'
            'shell_compress::tests::private_startup_modes_require_their_exact_arguments'
        )
    })
    if (!$names.Count) { throw 'No approved menu tests' }
}
if ($Prefix) {
    # Narrow the reviewed list only. No prefix goes to the test binary.
    $names = @($names | Where-Object { $_.StartsWith($Prefix + '::', [StringComparison]::Ordinal) })
    if (!$names.Count) { throw "No approved native tests under $Prefix" }
}

$shared = @('--locked','--jobs',"$Jobs",'--target-dir',$target,'--message-format=json-render-diagnostics')
$binaries = @('qing_desktop')
$helpers = @()
if (!$MenuReview) {
    $helpers = cargo build --manifest-path (Join-Path $project '../qzip-rs/Cargo.toml') --bins @shared |
        ConvertFrom-Json | Where-Object executable
    if ($LASTEXITCODE) { throw 'Worker build failed' }
    $binaries += @('qzip','qzip-worker')
}
$runner = cargo test --manifest-path (Join-Path $project 'Cargo.toml') --lib --no-run @shared |
    ConvertFrom-Json | Where-Object executable
if ($LASTEXITCODE) { throw 'Desktop service build failed' }

$stage = [IO.Directory]::CreateTempSubdirectory('qing-native-test-')
$original = $stage.FullName
try {
    foreach ($item in $binaries) {
        $matchesForItem = @(@($helpers) + @($runner) | Where-Object { $_.target.name -ceq $item })
        if ($matchesForItem.Count -ne 1) { throw "Missing or ambiguous $item" }
        [IO.File]::Copy($matchesForItem[0].executable, (Join-Path $original "$item.exe"))
    }
    $start = [Diagnostics.ProcessStartInfo]::new((Join-Path $original 'qing_desktop.exe'))
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.WorkingDirectory = $original
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.StandardOutputEncoding = [Text.Encoding]::UTF8
    $start.StandardErrorEncoding = [Text.Encoding]::UTF8
    foreach ($key in 'LOCALAPPDATA','APPDATA','TEMP','TMP') {
        $folder = $stage.CreateSubdirectory($key)
        $start.Environment[$key] = $folder.FullName
    }
    $start.Environment['TMPDIR'] = $start.Environment['TEMP']
    $start.Environment['QING_ZIP_ISOLATED'] = '1'
    $start.Environment['RUSTC'] = (Get-Command rustc -CommandType Application -ErrorAction Stop).Source
    $null = $start.Environment.Remove('OA_PREVIEW_FIXTURE_DIR')
    $null = $start.Environment.Remove('QING_ZIP_COM_TEST_ARGV_RECORDER')
    foreach ($name in @('--test-threads=1','--exact','--color','never') + $names) {
        $start.ArgumentList.Add($name)
    }
    $process = [Diagnostics.Process]::Start($start)
    $out = $process.StandardOutput.ReadToEndAsync()
    $err = $process.StandardError.ReadToEndAsync()
    if (!$process.WaitForExit(300000)) {
        $process.Kill($true)
        $process.WaitForExit()
        throw 'Desktop service tests timed out after 300 seconds'
    }
    $report = $out.GetAwaiter().GetResult() + $err.GetAwaiter().GetResult()
    $log = if ($MenuReview) { 'native-safe-menus.log' } else { 'native-safe.log' }
    $report | Tee-Object -FilePath (Join-Path $target $log)
    if ($process.ExitCode) { throw "Desktop service tests exited with $($process.ExitCode)" }
    foreach ($name in $names) {
        if (!$report.Contains("test $name ... ok")) { throw "Missing successful result for $name" }
    }
    "Verified $($names.Count) native desktop tests."
} finally {
    $temporary = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
    $resolved = (Resolve-Path -LiteralPath $original).Path
    if ($resolved -ne $original -or [IO.Path]::GetDirectoryName($resolved) -ne $temporary -or
        !$stage.Name.StartsWith('qing-native-test-') -or ($stage.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Skipped unexpected test directory $resolved"
    }
    Remove-Item -LiteralPath $resolved -Recurse -Force
}
