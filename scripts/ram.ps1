# Measures a running process's memory the way Task Manager reports it:
# "private working set" from the performance counters, and commit (private bytes).
# Dot-source this file, then call Start-App / Snap / Report.

function Start-App {
    param([Parameter(Mandatory)][string]$Exe, [string[]]$Arguments = @(), [string]$WorkingDirectory = ".")
    $p = Start-Process -FilePath $Exe -ArgumentList $Arguments -WorkingDirectory $WorkingDirectory -PassThru
    return $p
}

function Snap {
    param([Parameter(Mandatory)][System.Diagnostics.Process]$Process)
    $proc = Get-Process -Id $Process.Id -ErrorAction Stop
    $perf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -ErrorAction SilentlyContinue |
        Where-Object { $_.IDProcess -eq $proc.Id } | Select-Object -First 1
    $private = if ($perf) { [double]$perf.WorkingSetPrivate } else { 0 }
    [pscustomobject]@{
        Process            = $proc.ProcessName
        PrivateWorkingSetMB = [math]::Round($private / 1MB, 1)
        WorkingSetMB       = [math]::Round($proc.WorkingSet64 / 1MB, 1)
        CommitMB           = [math]::Round($proc.PrivateMemorySize64 / 1MB, 1)
        Threads            = $proc.Threads.Count
        Handles            = $proc.HandleCount
    }
}

function Measure-App {
    param(
        [Parameter(Mandatory)][string]$Label,
        [Parameter(Mandatory)][string]$Exe,
        [string[]]$Arguments = @(),
        [int]$WarmupSeconds = 45,
        [int]$Samples = 6,
        [int]$IntervalSeconds = 10
    )
    Write-Host "=== $Label ($Exe $($Arguments -join ' '))"
    $p = $null
    try {
        $p = Start-App -Exe $Exe -Arguments $Arguments
        Start-Sleep -Seconds $WarmupSeconds
        if ($p.HasExited) { Write-Host "exited with code $($p.ExitCode)"; return }
        $rows = @()
        for ($i = 0; $i -lt $Samples; $i++) {
            $s = Snap -Process $p
            Write-Host ("  {0,5}s  private {1,7} MB   working set {2,7} MB   commit {3,7} MB   threads {4,4}   handles {5,5}" -f ($WarmupSeconds + $i * $IntervalSeconds), $s.PrivateWorkingSetMB, $s.WorkingSetMB, $s.CommitMB, $s.Threads, $s.Handles)
            $rows += $s
            Start-Sleep -Seconds $IntervalSeconds
        }
        $first = $rows[0]; $last = $rows[-1]
        Write-Host ("  {0}: private {1} MB -> {2} MB after {3}s, commit {4} MB -> {5} MB" -f $Label, $first.PrivateWorkingSetMB, $last.PrivateWorkingSetMB, (($Samples - 1) * $IntervalSeconds), $first.CommitMB, $last.CommitMB)
        return $rows
    } finally {
        if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
        Start-Sleep -Seconds 3
    }
}
