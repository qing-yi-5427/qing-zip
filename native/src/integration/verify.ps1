#Requires -Version 7.3
# Pure catalog/validation tests only. Do not run the full unfiltered suite here.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Runner)
$ErrorActionPreference='Stop'
$cases=@(
    'no_registration_is_inferred_from_static_metadata'
    'refresh_carries_only_explicit_edits_by_extension'
    'filtered_selection_preserves_hidden_formats_and_global_review'
    'editor_selection_accepts_only_notepad_or_an_executable_path'
) | ForEach-Object { "integration::model::tests::$_" }
$stage=[IO.Directory]::CreateTempSubdirectory('qing-integration-tests-')
$root=$stage.FullName
try {
    $start=[Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Runner).Path)
    $start.UseShellExecute=$false
    $start.CreateNoWindow=$true
    $start.WorkingDirectory=$root
    $start.RedirectStandardOutput=$true
    $start.RedirectStandardError=$true
    $start.StandardOutputEncoding=[Text.Encoding]::UTF8
    $start.StandardErrorEncoding=[Text.Encoding]::UTF8
    foreach ($key in 'LOCALAPPDATA','APPDATA','TEMP','TMP') {
        $start.Environment[$key]=$stage.CreateSubdirectory($key).FullName
    }
    $start.Environment['QING_ZIP_ISOLATED']='1'
    foreach ($arg in @('--exact','--test-threads=1','--color','never')+$cases) { $start.ArgumentList.Add($arg) }
    $process=[Diagnostics.Process]::Start($start)
    $out=$process.StandardOutput.ReadToEndAsync()
    $err=$process.StandardError.ReadToEndAsync()
    if (!$process.WaitForExit(30000)) {
        $process.Kill($true)
        $process.WaitForExit()
        throw 'Integration model tests timed out'
    }
    $report=$out.GetAwaiter().GetResult()+$err.GetAwaiter().GetResult()
    $report
    if ($process.ExitCode) { throw "Integration model tests exited with $($process.ExitCode)" }
    foreach ($case in $cases) {
        if (!$report.Contains("test $case ... ok")) { throw "Missing successful result for $case" }
    }
    "Verified $($cases.Count) integration model tests."
} finally {
    $temporary=[IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
    $resolved=(Resolve-Path -LiteralPath $root).Path
    if ($resolved -ne $root -or [IO.Path]::GetDirectoryName($resolved) -ne $temporary -or
         !$stage.Name.StartsWith('qing-integration-tests-') -or ($stage.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Skipped unexpected test directory $resolved"
    }
    Remove-Item -LiteralPath $resolved -Recurse -Force
}
