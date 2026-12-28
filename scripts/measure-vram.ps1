<#
.SYNOPSIS
    Sample GPU memory for one running Lumit process on Windows.
.EXAMPLE
    ./scripts/measure-vram.ps1 -ProcessId 1234 -Seconds 900 -OutputPath ./vram.csv
.NOTES
    Start before playback. The counters cover all adapters for the selected PID.
    Dedicated and shared bytes are separate WDDM counters. Neither measures
    the whole card. Missing counter samples are left blank, never counted as zero.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateRange(1, 2147483647)][int]$ProcessId,
    [ValidateRange(1, 86400)][int]$Seconds = 600,
    [Parameter(Mandatory)][string]$OutputPath
)

$ErrorActionPreference = 'Stop'
$process = Get-Process -Id $ProcessId
$null = $process.Handle
$filter = "Name LIKE 'pid_$($ProcessId)[_]%'"
function Read-GpuMemory {
    Get-CimInstance -ClassName Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -Filter $filter
}

$initial = @(Read-GpuMemory)
if (!$initial.Count) { throw 'No GPU memory counters for this PID. Open a composition first.' }
$path = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputPath)
$file = [IO.File]::Open($path, 'CreateNew', 'Write', 'Read')
try {
    $writer = [IO.StreamWriter]::new($file)
    $writer.AutoFlush = $true
    $writer.WriteLine('elapsed_ms,dedicated_bytes,shared_bytes,working_bytes,private_bytes,handles')
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while (!$process.HasExited -and $timer.Elapsed.TotalSeconds -lt $Seconds) {
        $tick = $timer.ElapsedMilliseconds
        $samples = @(Read-GpuMemory)
        $process.Refresh()
        if ($process.HasExited) { break }
        $dedicated = $null
        $shared = $null
        if ($samples.Count) {
            $dedicated = [long]($samples | Measure-Object DedicatedUsage -Sum).Sum
            $shared = [long]($samples | Measure-Object SharedUsage -Sum).Sum
        }
        $writer.WriteLine((@(
            $timer.ElapsedMilliseconds, $dedicated, $shared,
            $process.WorkingSet64, $process.PrivateMemorySize64, $process.HandleCount
        ) -join ','))
        $wait = 1000 - ($timer.ElapsedMilliseconds - $tick)
        if ($wait -gt 0) { Start-Sleep -Milliseconds $wait }
    }
} finally {
    if ($writer) { $writer.Dispose() }
    $file.Dispose()
    $process.Dispose()
}
