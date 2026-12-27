# Windows only. Build with cargo build -p comsolq-engine --features restart-probe first.
# Runs one local TipSweep through two starts of the same temporary task.
[CmdletBinding()]
param(
    [string]$ComsolBin = "$env:ProgramFiles\COMSOL\COMSOL64\Multiphysics\bin\win64",
    [string]$Engine = "$PSScriptRoot\..\target\debug\comsolq-engine.exe"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if ($env:RUN_HISTORY_PARENT_ID -cnotmatch '\A[a-zA-Z0-9_-]{1,96}\z') {
    $shell = [Diagnostics.Process]::GetCurrentProcess().MainModule.FileName
    $root = Split-Path -Parent $PSScriptRoot
    $parameters = @(
        '-3', '-B', "$PSScriptRoot\run_history.py", '--root', $root, '--project', 'comsolrunner',
        '--module', 'restart', '--', $shell, '-NoProfile', '-File', $PSCommandPath,
        '-ComsolBin', $ComsolBin, '-Engine', $Engine
    )
    & py @parameters
    if ($LASTEXITCODE -ne 0) { throw "Restart check failed ($LASTEXITCODE)." }
    return
}

function Build-TipSweep {
    Copy-Item -LiteralPath "$PSScriptRoot\..\docs\agents\TipSweep.java" -Destination $work
    $folder = (New-Item -ItemType Directory -Path "$work\compiler").FullName
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = "$ComsolBin\comsolcompile.exe"
    $start.WorkingDirectory = $work
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.WindowStyle = 'Hidden'
    $start.EnvironmentVariables['TMP'] = $folder
    $start.EnvironmentVariables['TEMP'] = $folder
    $start.Arguments = @(
        '-migrateprefs off'
        "-prefsdir ""$folder\prefs"" -configuration ""$folder\configuration"""
        "-data ""$folder\data"" -tmpdir ""$folder\tmp"" -recoverydir ""$folder\recovery"""
        """$work\TipSweep.java"""
    ) -join ' '
    $compiler = [Diagnostics.Process]::Start($start)
    try {
        if (!$compiler.WaitForExit(90000)) {
            throw "The compiler did not exit within 90 seconds. Check process $($compiler.Id)."
        }
        if ($compiler.ExitCode -ne 0 -or !(Test-Path -LiteralPath "$work\TipSweep.class" -PathType Leaf)) {
            throw "Could not compile TipSweep.java (exit code $($compiler.ExitCode))."
        }
    } finally {
        $compiler.Dispose()
    }
}

function Assert-ProbeSucceeded {
    if (Test-Path -LiteralPath "$work\error.txt") {
        throw [IO.File]::ReadAllText("$work\error.txt")
    }
}

function Wait-ProbeRecord([string]$Name, [int]$Seconds) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while ($true) {
        Assert-ProbeSucceeded
        if (Test-Path -LiteralPath "$work\$Name") {
            return [IO.File]::ReadAllText("$work\$Name") | ConvertFrom-Json
        }
        $left = [Math]::Ceiling($Seconds - $timer.Elapsed.TotalSeconds)
        if ($left -le 0) {
            throw "No $Name after $Seconds seconds. Check the task and the probe build."
        }
        $notice = Wait-Event -SourceIdentifier $nameOfTask -Timeout $left
        if ($null -ne $notice) { Remove-Event -EventIdentifier $notice.EventIdentifier }
    }
}

function Wait-EngineExit([int]$EngineId) {
    try {
        $process = [Diagnostics.Process]::GetProcessById($EngineId)
    } catch [ArgumentException] {
        return # Already gone.
    }
    try {
        if (!$process.WaitForExit(10000)) { throw "Engine $EngineId did not exit within 10 seconds." }
    } finally {
        $process.Dispose()
    }
}

function Assert-SameRun($Expected, $Record) {
    if ($Record.run.pid -ne $Expected.pid -or $Record.run.created -ne $Expected.created -or
        $Record.run.job -cne $Expected.job) {
        throw 'The COMSOL process, its creation time or its Windows job changed.'
    }
}

function Test-EngineRestart {
    Start-ScheduledTask -InputObject $task
    $running = Wait-ProbeRecord 'running.json' 140
    if ($running.enginePid -le 0 -or $running.run.pid -le 0 -or $running.run.created -le 0 -or
        $running.run.job -cne "Local\$nameOfTask") {
        throw 'Invalid process identity in running.json.'
    }
    Wait-EngineExit $running.enginePid
    Assert-ProbeSucceeded
    # Hold no process handle across either engine exit or the restart.
    $child = [Diagnostics.Process]::GetProcessById($running.run.pid)
    try {
        if ($child.StartTime.ToFileTimeUtc() -ne $running.run.created -or $child.HasExited) {
            throw 'Could not find the original live COMSOL process between engine starts.'
        }
    } finally {
        $child.Dispose()
    }
    Start-ScheduledTask -InputObject $task
    $recovered = Wait-ProbeRecord 'recovered.json' 30
    Assert-SameRun $running.run $recovered
    if ($recovered.enginePid -le 0 -or $recovered.enginePid -eq $running.enginePid) {
        throw 'Expected a new engine process.'
    }

    $progress = Wait-ProbeRecord 'progress.json' 200
    Assert-SameRun $running.run $progress
    if ($progress.enginePid -ne $recovered.enginePid -or $recovered.frequencyHz -lt $running.frequencyHz -or
        $progress.frequencyHz -le $recovered.frequencyHz) {
        throw 'The second engine did not observe a later frequency in the same sweep.'
    }
    Write-Output "Parameter freq in batch.log during exit, recovery and later progress (Hz): $($running.frequencyHz) -> $($recovered.frequencyHz) -> $($progress.frequencyHz)."
    $finished = Wait-ProbeRecord 'finished.json' 200
    Assert-SameRun $running.run $finished
    if ($finished.enginePid -ne $recovered.enginePid -or $finished.exitCode -ne 0) {
        throw 'The second engine did not report a successful COMSOL exit.'
    }
    Wait-EngineExit $recovered.enginePid
    Assert-ProbeSucceeded
    $log = [IO.File]::ReadAllText("$work\script.log")
    if ([regex]::Matches($log, '(?m)^\[config\] ').Count -ne 1 -or
        [regex]::Matches($log, '(?m)^ALL DONE\r?$').Count -ne 1) {
        throw 'Expected exactly one [config] and one ALL DONE in script.log.'
    }
    foreach ($file in 'tip.csv', 'field.png') {
        if ((Get-Item -LiteralPath "$work\$file").Length -le 0) { throw "$file is empty." }
    }
    Write-Output "Engines $($running.enginePid) and $($recovered.enginePid) saw the same COMSOL run."
    Write-Output "PID $($running.run.pid), created $($running.run.created), job $($running.run.job)."
}

function Invoke-RestartProbe {
    # Queue renames before either start, including any that arrive between a file check and Wait-Event.
    $watcher = [IO.FileSystemWatcher]::new($work)
    try {
        Register-ObjectEvent -InputObject $watcher -EventName Renamed -SourceIdentifier $nameOfTask
        try {
            $watcher.EnableRaisingEvents = $true
            Test-EngineRestart
        } finally {
            Unregister-Event -SourceIdentifier $nameOfTask
            Get-Event | Where-Object SourceIdentifier -eq $nameOfTask | ForEach-Object {
                Remove-Event -EventIdentifier $_.EventIdentifier
            }
        }
    } finally {
        $watcher.Dispose()
    }
}

function Assert-NoLinks([string]$Folder) {
    foreach ($item in Get-ChildItem -LiteralPath $Folder -Force) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw "Refusing to remove a link: $($item.FullName)"
        }
        if ($item.PSIsContainer) { Assert-NoLinks $item.FullName }
    }
}

$Engine = (Get-Item -LiteralPath $Engine).FullName
$ComsolBin = (Get-Item -LiteralPath "$ComsolBin\comsolbatch.exe").DirectoryName
$temp = [IO.Path]::GetTempPath()
foreach ($path in $temp, $ComsolBin, $Engine) {
    if ($path -notmatch '^[a-z]:\\' -or [IO.DriveInfo]::new($path.Substring(0, 3)).DriveType -ne 'Fixed') {
        throw "Expected a local path: $path"
    }
}

$nameOfTask = 'comsolq-probe-' + [Guid]::NewGuid().ToString('N')
$work = (New-Item -ItemType Directory -Path (Join-Path $temp $nameOfTask)).FullName
try {
    Build-TipSweep
    $userId = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    $principal = New-ScheduledTaskPrincipal -UserId $userId -LogonType Interactive -RunLevel Limited
    $settings = New-ScheduledTaskSettingsSet -MultipleInstances Parallel -Hidden -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Minutes 5)
    $arguments = "--restart-probe ""$work"" ""$ComsolBin"""
    $action = New-ScheduledTaskAction -Execute $Engine -Argument $arguments -WorkingDirectory $work
    $task = Register-ScheduledTask -TaskPath '\' -TaskName $nameOfTask -Action $action -Principal $principal -Settings $settings
    try {
        Invoke-RestartProbe
    } finally {
        $current = Get-ScheduledTask -TaskPath '\' -TaskName $nameOfTask
        if ($current.Actions.Count -ne 1 -or $current.Actions[0].Execute -ne $Engine -or
            $current.Actions[0].Arguments -cne $arguments -or $current.Actions[0].WorkingDirectory -ne $work) {
            throw "Task $nameOfTask changed. Refusing to remove it."
        }
        Unregister-ScheduledTask -InputObject $current -Confirm:$false
    }

    $expected = Join-Path ([IO.Path]::GetTempPath()) $nameOfTask
    $root = Get-Item -LiteralPath $work -Force
    if ($nameOfTask -cnotmatch '^comsolq-probe-[0-9a-f]{32}$' -or !$root.PSIsContainer -or
        (Resolve-Path -LiteralPath $work).ProviderPath -ne $expected -or
        ($root.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Refusing to remove an unexpected probe folder.'
    }
    Assert-NoLinks $work
    Remove-Item -LiteralPath $work -Recurse -Force
    Write-Output 'Passed. One TipSweep reported ALL DONE with tip.csv and field.png.'
} catch {
    Write-Warning "Check the probe folder $work before cleanup."
    throw
}
