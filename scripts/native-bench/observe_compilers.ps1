# Run synchronously in a separate PowerShell console. No tracing, elevation or system changes.
# Stop after the supplied duration or by creating an empty concluded.txt next to the log.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^[A-Za-z0-9_-]+$')][string]$Run,
    [ValidateRange(1, 14400)][int]$Seconds = 1800
)
$ErrorActionPreference = 'Stop'
$parent = Join-Path $PSScriptRoot '../../evidence/baseline'
$directory = Join-Path $parent $Run
if (-not (Test-Path -LiteralPath $directory -PathType Container)) {
    throw 'Create the dedicated evidence/baseline/<Run> output directory first.'
}
$path = Join-Path $directory 'compiler-observations.txt'
$done = Join-Path $directory 'concluded.txt'
if (Test-Path -LiteralPath $done) { throw 'This run has already ended.' }
'utc action name pid started_utc' | Out-File -LiteralPath $path -Encoding utf8 -NoClobber

function Write-QingCompilerObservation([string]$Line) {
    $Line | Add-Content -LiteralPath $path -Encoding utf8
    Write-Output $Line
}

$cutoff = [datetime]::UtcNow.AddSeconds($Seconds)
$seen = @{}
Write-QingCompilerObservation "$([datetime]::UtcNow.ToString('o')) begin"
while ([datetime]::UtcNow -lt $cutoff) {
    $now = [datetime]::UtcNow.ToString('o')
    $current = @{}
    $names = 'cargo', 'rustc', 'link', 'cl', 'msbuild', 'clang', 'ld'
    foreach ($process in @(Get-Process -Name $names -ErrorAction SilentlyContinue)) {
        $started = try { $process.StartTime.ToUniversalTime().ToString('o') } catch { '-' }
        $key = "$($process.ProcessName) $($process.Id) $started"
        $current[$key] = $true
        if (-not $seen.ContainsKey($key)) {
            Write-QingCompilerObservation "$now observed $key"
        }
    }
    foreach ($key in $seen.Keys) {
        if (-not $current.ContainsKey($key)) {
            Write-QingCompilerObservation "$now no-longer-visible $key"
        }
    }
    $seen = $current
    if (Test-Path -LiteralPath $done) { break }
    Start-Sleep -Milliseconds 1000
}
Write-QingCompilerObservation "$([datetime]::UtcNow.ToString('o')) end"
