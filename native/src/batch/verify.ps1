#Requires -Version 7.3
# Pass the x64 library test executable and its matching worker build.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Runner,
    [Parameter(Mandatory)][string]$WorkerDirectory
)
$ErrorActionPreference = 'Stop'
$cases = @(
    'windows_projection_preserves_exact_parent_and_original_numbers'
    'ordinary_test_and_extract_verify_real_output'
    'stop_seals_smart_resume_and_stale_discard_cannot_remove_outputs'
    'cancel_between_admission_and_spawn_stops_next_and_releases_guard'
    'batch_receipt_never_contains_passwords_or_approval'
    'overwrite_requires_review_and_rejects_a_late_arrival'
    'skip_retry_pins_members_output_and_source_revision'
    'full_skip_is_not_reported_as_a_successful_write'
    'deep_uses_an_independent_directory_and_keeps_originals'
    'abrupt_process_exit_preserves_only_the_unstarted_tail'
    'partial_failure_never_offers_an_unverified_member_retry'
    'new_batch_does_not_displace_a_suspended_queue'
    'a_missing_source_can_be_retried_without_repeating_success'
    'group::deep_groups_sharing_a_source_do_not_publish_two_copies'
    'group::deep_limits_are_cumulative_and_resume_is_bound_to_the_reviewed_node'
    'group::deep_can_resume_at_each_source_folder_without_shared_parent'
    'group::ending_a_deep_session_keeps_its_recovery_directory'
    'group::sensitive_deep_operations_stay_unstarted_without_confirmation'
    'group::group_credentials_require_explicit_group_selection'
    'group::abrupt_exit_after_group_admission_never_offers_untouched_siblings'
    'group::second_and_first_volumes_publish_one_verified_output'
) | ForEach-Object { "batch::tests::$_" }
$cases += 'batch::limits::tests::exact_limits_survive_gib_editing'
$cases += 'batch::deep::tests::an_unknown_source_is_neither_confirmed_retained_nor_recycled'
$cases += 'batch::holds::tests::checking_a_row_does_not_grant_consent_after_refresh'
$cases += 'batch::holds::tests::ambiguous_ids_and_excess_selections_never_enter_a_review'
$stage = [IO.Directory]::CreateTempSubdirectory('qing-batch-tests-')
$root = $stage.FullName
try {
    foreach ($helper in 'qzip.exe','qzip-worker.exe') {
        Copy-Item -LiteralPath (Join-Path $WorkerDirectory $helper) -Destination $root
    }
    # Release helpers never look outside their own directory for codecs.
    # Copy only manifest entries into this run's temporary profile.
    $runtime = Join-Path $WorkerDirectory 'runtime'
    if (!(Test-Path -LiteralPath $runtime -PathType Container)) {
        $runtime = Join-Path $PSScriptRoot '../../../runtime'
    }
    foreach ($engine in '7zip','nanazip') {
        $source = Join-Path $runtime $engine
        $target = $stage.CreateSubdirectory("runtime/$engine").FullName
        $manifest = Join-Path $source 'provenance.json'
        $files = (Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json -AsHashtable).files
        foreach ($name in $files.Keys) {
            if ($name -match '[:/\\]' -or $name -in @('.', '..')) { throw 'Invalid runtime name' }
            $file = Join-Path $source $name
            if ((Get-FileHash -LiteralPath $file).Hash -ne $files[$name]) { throw "Runtime mismatch $name" }
            Copy-Item -LiteralPath $file -Destination $target
        }
        Copy-Item -LiteralPath $manifest -Destination $target
    }
    $exe = Join-Path $root 'batch-test.exe'
    Copy-Item -LiteralPath $Runner -Destination $exe
    $start = [Diagnostics.ProcessStartInfo]::new($exe)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.WorkingDirectory = $root
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.StandardOutputEncoding = [Text.Encoding]::UTF8
    $start.StandardErrorEncoding = [Text.Encoding]::UTF8
    $start.Environment['QING_ZIP_ISOLATED']='1'
    foreach ($key in 'LOCALAPPDATA','APPDATA','TEMP','TMP') {
        $start.Environment[$key] = $stage.CreateSubdirectory($key).FullName
    }
    foreach ($key in 'QING_BATCH_TEST','QING_BATCH_PHASE','QING_ZIP_COM_TEST_ARGV_RECORDER') {
        $null = $start.Environment.Remove($key)
    }
    foreach ($arg in @('--exact','--test-threads=1','--color','never') + $cases) { $start.ArgumentList.Add($arg) }
    $process = [Diagnostics.Process]::Start($start)
    $out = $process.StandardOutput.ReadToEndAsync()
    $err = $process.StandardError.ReadToEndAsync()
    if (!$process.WaitForExit(180000)) {
        $process.Kill($true)
        $process.WaitForExit()
        throw 'Batch tests timed out after 180 seconds'
    }
    $report = $out.GetAwaiter().GetResult() + $err.GetAwaiter().GetResult()
    $report
    if ($process.ExitCode) { throw "Batch tests exited with $($process.ExitCode)" }
    foreach ($case in $cases) {
        if (!$report.Contains("test $case ... ok")) { throw "Missing successful result for $case" }
    }
    "Verified $($cases.Count) native batch tests."
} finally {
    $temporary = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
    $resolved = (Resolve-Path -LiteralPath $root).Path
    if ($resolved -ne $root -or [IO.Path]::GetDirectoryName($resolved) -ne $temporary -or
        !$stage.Name.StartsWith('qing-batch-tests-') -or ($stage.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Skipped unexpected test directory $resolved"
    }
    Remove-Item -LiteralPath $resolved -Recurse -Force
}
