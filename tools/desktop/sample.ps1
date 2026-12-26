param([int]$WindowId, [int]$EngineId, [int]$Seconds, [switch]$Pages)
$ErrorActionPreference = 'Stop'
Add-Type -Name Desktop -Namespace Runner -MemberDefinition @"
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool IsIconic(System.IntPtr handle);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool IsWindowVisible(System.IntPtr handle);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr handle, int command);
"@
Add-Type -Path (Join-Path $PSScriptRoot 'Energy.cs')
$window = Get-Process -Id $WindowId
$clock = [Diagnostics.Stopwatch]::StartNew()

function Wait-ForSample([int]$Duration) {
    if ($window.WaitForExit(1000 * $Duration)) { throw 'The test window closed.' }
    $window.Refresh()
}

function Get-DesktopReadings([bool]$Hidden) {
    if (Get-Process -Name cargo,rustc,link,cl,comsolbatch,MSBuild -ErrorAction SilentlyContinue) {
        throw 'Wait for builds and tests to finish.'
    }
    $window.Refresh()
    if (!$handle -or ![Runner.Desktop]::IsWindowVisible($handle) -or [Runner.Desktop]::IsIconic($handle) -ne $Hidden) {
        throw "Expected minimized=$Hidden. Handle=$handle, visible=$([Runner.Desktop]::IsWindowVisible($handle)), minimized=$([Runner.Desktop]::IsIconic($handle))."
    }
    $tasks = Get-CimInstance Win32_Process -Filter "ProcessId=$WindowId OR ProcessId=$EngineId OR Name='msedgewebview2.exe'"
    $group = @($WindowId)
    do {
        $children = @($tasks | Where-Object { $_.ParentProcessId -in $group -and $_.ProcessId -notin $group })
        $group += @($children | ForEach-Object ProcessId)
    } while ($children.Count)
    if ($group.Count -lt 3) { throw 'The isolated WebView2 process tree is missing.' }
    $stats = Get-CimInstance Win32_PerfRawData_PerfProc_Process | Where-Object { $_.IDProcess -in ($group + $EngineId) }
    $rows = foreach ($task in $tasks | Where-Object { $_.ProcessId -in ($group + $EngineId) }) {
        $stat = $stats | Where-Object IDProcess -eq $task.ProcessId
        if (!$stat) { throw 'Process set changed during measurement.' }
        $role = if ($task.ProcessId -eq $WindowId) { 'window' }
                elseif ($task.ProcessId -eq $EngineId) { 'engine' }
                elseif ($task.CommandLine -match '--type=([a-z-]+)') { $Matches[1] }
                else { 'browser' }
        [pscustomobject]@{ role=$role; id=$task.ProcessId; privateWS=$stat.WorkingSetPrivate
            cpu=([double]$task.KernelModeTime + [double]$task.UserModeTime) / 1e4
            read=$task.ReadTransferCount; written=$task.WriteTransferCount }
    }
    $elapsed = $clock.Elapsed.TotalSeconds
    $gpu = Get-CimInstance Win32_PerfRawData_GPUPerformanceCounters_GPUEngine |
        Where-Object { $_.Name -match '^pid_(\d+)_' -and [int]$Matches[1] -in ($group + $EngineId) }
    $watts = if (Get-Command nvidia-smi -ErrorAction SilentlyContinue) {
        nvidia-smi --query-gpu=power.draw --format=csv,noheader,nounits
    }
    # The package includes its cores. Summing every RAPL channel would double count them.
    $meters = [Runner.Energy]::Boards()
    Get-CimInstance Win32_PerfRawData_PowerMeterCounter_EnergyMeter -ErrorAction SilentlyContinue |
        Where-Object Name -Match '^RAPL_Package\d+_PKG$' |
        ForEach-Object { $meters[$_.Name] = [double]$_.Energy * 3.6e-9 }
    return @{ rows=$rows; gpu=$gpu; seconds=$elapsed; boardWatts=$watts
        meters=$meters; stamp=$clock.Elapsed.TotalSeconds }
}

function Write-Interval([bool]$Hidden) {
    $a = Get-DesktopReadings $Hidden
    Wait-ForSample $Seconds
    $b = Get-DesktopReadings $Hidden
    if (Compare-Object $a.rows.id $b.rows.id) {
        # WebView2 may retire a utility process. Discard the entire interval in that case.
        'Process set changed. Repeating this interval once.'
        $a = $b
        Wait-ForSample $Seconds
        $b = Get-DesktopReadings $Hidden
        if (Compare-Object $a.rows.id $b.rows.id) { throw 'Process set changed again.' }
    }
    $elapsed = $b.seconds - $a.seconds
    "Minimized=$Hidden  $([math]::Round($elapsed,3)) s  Board watts at endpoints (all apps): $($a.boardWatts), $($b.boardWatts)"
    foreach ($meter in $b.meters.Keys | Sort-Object) {
        if (!$a.meters.ContainsKey($meter)) { continue }
        $joules = $b.meters[$meter] - $a.meters[$meter]
        if ($joules -le 0) { continue }
        '  {0} (all apps) {1:F2} J, {2:F2} W' -f $meter, $joules, ($joules / ($b.stamp - $a.stamp))
    }
    foreach ($component in 'Window','Engine') {
        $ids = @($a.rows | Where-Object { ($_.id -eq $EngineId) -eq ($component -eq 'Engine') } | ForEach-Object id)
        $old = $a.rows | Where-Object id -in $ids
        $new = $b.rows | Where-Object id -in $ids
        if ($env:DESKTOP_CPU_DETAIL -eq '1') {
            foreach ($item in $new) {
                $before = $old | Where-Object id -eq $item.id
                '  {0} CPU {1:F3}%' -f $item.role, (($item.cpu - $before.cpu) / (10 * $elapsed))
            }
        }
        $totals = @{}
        foreach ($key in 'cpu','read','written','privateWS') {
            $u = ($old | Measure-Object -Property $key -Sum).Sum
            $v = ($new | Measure-Object -Property $key -Sum).Sum
            $totals[$key] = if ($key -eq 'privateWS') { ($u + $v) / 2MB } else { $v - $u }
        }
        $busy = 0.0
        $pairs = 0
        foreach ($row in $b.gpu) {
            if ($row.Name -notmatch '^pid_(\d+)_' -or [int]$Matches[1] -notin $ids) { continue }
            $start = $a.gpu | Where-Object Name -eq $row.Name
            if (!$start) { continue }
            $pairs++
            $busy += ($row.RunningTime - $start.RunningTime) / 10000
        }
        $gpuTime = if ($pairs) { '{0:F2} ms' -f $busy } else { 'n/a' }
        '{0}  CPU {1:F3}% of one core  private WS {2:F2} MiB  GPU engines {3}  process I/O {4}/{5} B' -f $component,
            ($totals.cpu / (10 * $elapsed)), $totals.privateWS, $gpuTime, $totals.read, $totals.written
    }
}

Wait-ForSample 8
$handle = $window.MainWindowHandle
if (!$handle) { throw 'No test window.' }
if ([Runner.Desktop]::IsIconic($handle)) { [void][Runner.Desktop]::ShowWindow($handle,9) }
Wait-ForSample 2
try {
    if ($Pages) {
        foreach ($name in 'Jobs','Projects') {
            $name
            node (Join-Path $PSScriptRoot 'page.mjs') $name
            if ($LASTEXITCODE) { throw "Could not open $name." }
            Wait-ForSample 6
            Write-Interval $false
        }
    } else {
        Write-Interval $false
        [void][Runner.Desktop]::ShowWindow($handle,6)
        Wait-ForSample 6
        Write-Interval $true
    }
} finally {
    [void][Runner.Desktop]::ShowWindow($handle,9)
    $children = Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe' AND ParentProcessId=$WindowId"
    $web = @($children | ForEach-Object { Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue })
    if (!$window.HasExited) {
        [void]$window.CloseMainWindow()
        if (!$window.WaitForExit(8000)) { throw 'Test window did not close.' }
    }
    foreach ($child in $web) {
        if (!$child.WaitForExit(8000)) { throw 'WebView is still in use.' }
    }
}
