#Requires -Version 7.0
# Measure the editor loop in an isolated, simulated window. This counts UI
# frames, not frames delivered by the compositor to a physical display.
param([string]$Executable = (Join-Path $PSScriptRoot '../target/release/Silah.exe'))
$ErrorActionPreference = 'Stop'
$log = Join-Path $env:TEMP ('Silah timing ' + [guid]::NewGuid().ToString('N') + '.log')
$previous = $env:SILAH_CAPTURE
try {
    $env:SILAH_CAPTURE = $null
    $app = Start-Process -FilePath $Executable -ArgumentList '--demo' -WindowStyle Hidden -PassThru -RedirectStandardOutput $log
    try {
        Start-Sleep -Seconds 3
        $app.Refresh()
        if ($app.HasExited) {throw 'Simulated editor exited early.'}
        $start = $app.TotalProcessorTime
        $watch = [Diagnostics.Stopwatch]::StartNew()
        $gpu = @()
        try {
            $gpu = @(Get-Counter '\GPU Engine(*)\Utilization Percentage' -MaxSamples 6 -SampleInterval 1 -ErrorAction SilentlyContinue |
                ForEach-Object {
                    $samples = $_.CounterSamples | Where-Object { $_.InstanceName -like "pid_$($app.Id)_*engtype_3D" }
                    if ($samples) { ($samples | Measure-Object -Property CookedValue -Sum).Sum }
                })
        } catch { Write-Warning 'GPU engine counters unavailable.' }
        if ($watch.Elapsed.TotalSeconds -lt 6) {Start-Sleep -Milliseconds ([int](6000 - $watch.Elapsed.TotalMilliseconds))}
        $app.Refresh()
        if ($app.HasExited) {throw 'Editor stopped mid-sample.'}
        $cpu = ($app.TotalProcessorTime - $start).TotalMilliseconds
        $elapsed = $watch.Elapsed.TotalSeconds
        $memory = $app.WorkingSet64 / 1MB
    } finally {
        if (!$app.HasExited) {
            [void]$app.CloseMainWindow()
            if (!$app.WaitForExit(2500)) { $app.Kill(); $app.WaitForExit() }
        }
    }
    $header = Get-Content -LiteralPath $log -TotalCount 1
    if ($header -notmatch 'Refresh mHz Some\((\d+)\)') {throw 'No monitor rate reported.'}
    $hz = [int]$Matches[1] / 1000
    $times = @(Get-Content -LiteralPath $log | ForEach-Object {
        if ($_ -match '^Frame \d+ ([\d.]+)$' -and [double]$Matches[1] -ge 3) {[double]$Matches[1]}
    })
    if ($times.Count -lt 2) {throw 'Insufficient frames.'}
    $deltas = for ($j=1; $j -lt $times.Count; $j++) {1000*($times[$j]-$times[$j-1])}
    $d = $deltas | Sort-Object
    $measured = ($times.Count-1)/($times[-1]-$times[0])
    [pscustomobject]@{
        DisplayHz = $hz
        Frames = $times.Count
        UiFramesPerSecond = [Math]::Round($measured,2)
        MedianMs = [Math]::Round($d[[int]($d.Count*0.50)],3)
        P95Ms = [Math]::Round($d[[int]($d.Count*0.95)],3)
        OverTwoRefreshes = @($d | Where-Object {$_ -gt (2000/$hz)}).Count
        SampleSeconds = [Math]::Round($elapsed,2)
        WorkingMiB = [Math]::Round($memory,1)
        ProcessCpuMs = [Math]::Round($cpu)
        CpuPercentOfMachine = [Math]::Round($cpu / ($elapsed*10*[Environment]::ProcessorCount),2)
        Average3DEnginePercent = if ($gpu.Count) {[Math]::Round(($gpu | Measure-Object -Average).Average,2)}
    }
    if ($measured -gt 1.05 * $hz) {throw "The UI is outrunning the reported $hz Hz display."}
} finally {
    $env:SILAH_CAPTURE = $previous
    if (Test-Path -LiteralPath $log) {Remove-Item -LiteralPath $log}
}
