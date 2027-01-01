# Embedded in comsolq. All paths are data passed by the caller.
$ErrorActionPreference = 'Stop'
if ($env:COMSOLQ_HOME -or $env:COMSOLQ_REPLAY -or
    $env:RUNNER_HOME -ne (Join-Path ([Environment]::GetFolderPath('UserProfile')) '.comsol-runner')) {
    throw 'Login setup needs the default runner folder.'
}
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$name = 'COMSOL runner ' + $identity.User.Value
$bin = Join-Path $env:RUNNER_HOME 'bin'
$marker = Join-Path $bin '.installed'
$engine = Join-Path $bin 'comsolq-engine.exe'
$window = Join-Path $bin 'comsol-runner.exe'
$cli = Join-Path $bin 'comsolq.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'COMSOL runner.lnk'
$installed = Test-Path -LiteralPath $marker -PathType Leaf
if ($env:RUNNER_ACTION -ne 'install' -and !$installed) { throw 'The runner is not installed.' }

function Assert-RunnerFolder([string]$Folder) {
    if ((Test-Path -LiteralPath $Folder) -and
        ((Get-Item -LiteralPath $Folder -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "The runner cannot install through a link. $Folder"
    }
}

# Keep expandable entries such as %USERPROFILE% exactly as the owner wrote them.
function Set-RunnerPath([bool]$Enabled) {
    $added = Join-Path $bin '.added-to-path'
    if (!$Enabled -and !(Test-Path -LiteralPath $added)) { return }
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
    try {
        $raw = $key.GetValue('Path', $null, 'DoNotExpandEnvironmentNames')
        $kind = if ($null -eq $raw) { 'ExpandString' } else { $key.GetValueKind('Path') }
        $entries = if ($raw) { $raw.Split(';') }
        if ($Enabled) {
            if ($entries -contains $bin) { return }
            $value = if ($raw) { (@($entries) + $bin) -join ';' } else { $bin }
            [IO.File]::WriteAllText($added, 'comsolq')
        } else {
            $value = ($entries | Where-Object { $_ -ne $bin }) -join ';'
        }
        $key.SetValue('Path', $value, $kind)
        if (!$Enabled) { Remove-Item -LiteralPath $added }
    } finally {
        $key.Close()
    }
}

Assert-RunnerFolder $env:RUNNER_HOME
Assert-RunnerFolder $bin
Assert-RunnerFolder $marker
Assert-RunnerFolder (Join-Path $bin '.added-to-path')
$task = Get-ScheduledTask -TaskPath '\' | Where-Object { $_.TaskName -eq $name }
$managed = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\Builder Apps\comsolrunner\current'
if ($task -and $task.Actions.Count -eq 1 -and $task.Actions.Execute -eq "$managed\comsolq-engine.exe") {
    if ($env:RUNNER_ACTION -notin 'start','disable') { throw 'Use Builder to manage the installed desktop.' }
    $engine = $task.Actions.Execute
}
if ($task -and (!$installed -or $task.Actions.Execute -ne $engine)) {
    throw 'Another program owns the login task.'
}
switch ($env:RUNNER_ACTION) {
    'disable' {
        if ($task) { Disable-ScheduledTask -InputObject $task | Out-Null }
    }
    'start' {
        if (!$task) { throw 'Missing login task. Run comsolq engine install again.' }
        Enable-ScheduledTask -InputObject $task | Out-Null
        Start-ScheduledTask -TaskName $name -TaskPath '\'
    }
    'install' {
        $shell = New-Object -ComObject WScript.Shell
        if ((Test-Path -LiteralPath $shortcut) -and (!$installed -or $shell.CreateShortcut($shortcut).TargetPath -ne $window)) {
            throw 'The Start menu shortcut is already in use.'
        }
        [IO.Directory]::CreateDirectory($bin) | Out-Null
        $programs = [ordered]@{}
        $programs[$engine] = Join-Path (Split-Path -LiteralPath $env:RUNNER_CLI) 'comsolq-engine.exe'
        $programs[$cli] = $env:RUNNER_CLI
        $programs[$window] = $env:RUNNER_WINDOW
        foreach ($target in $programs.Keys) {
            if (!$installed -and (Test-Path -LiteralPath $target)) { throw "Already in use. $target" }
            Assert-RunnerFolder $target
            if (!(Test-Path -LiteralPath $programs[$target] -PathType Leaf)) { throw "Missing program. $target" }
        }
        [IO.File]::WriteAllText($marker, 'comsolq')
        foreach ($target in $programs.Keys) {
            if ($target -eq $programs[$target]) { continue }
            $stage = Join-Path $bin ([IO.Path]::GetRandomFileName())
            try {
                [IO.File]::Copy($programs[$target], $stage)
                if ([IO.File]::Exists($target)) { [IO.File]::Replace($stage, $target, [NullString]::Value) }
                else { [IO.File]::Move($stage, $target) }
            } finally {
                if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage }
            }
        }
        $link = $shell.CreateShortcut($shortcut)
        $link.TargetPath = $window
        $link.WorkingDirectory = $bin
        $link.Save()
        Set-RunnerPath $true
        $action = New-ScheduledTaskAction -Execute $engine -Argument '--login' -WorkingDirectory $bin
        $trigger = New-ScheduledTaskTrigger -AtLogOn -User $identity.Name
        $user = New-ScheduledTaskPrincipal -UserId $identity.Name -LogonType Interactive -RunLevel Limited
        $settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
        Register-ScheduledTask -TaskName $name -TaskPath '\' -Action $action -Trigger $trigger -Principal $user -Settings $settings -Force | Out-Null
    }
    'uninstall' {
        if ($task) { Unregister-ScheduledTask -InputObject $task -Confirm:$false }
        if (Test-Path -LiteralPath $shortcut) {
            $shell = New-Object -ComObject WScript.Shell
            if ($shell.CreateShortcut($shortcut).TargetPath -eq $window) { Remove-Item -LiteralPath $shortcut }
        }
        Set-RunnerPath $false
        foreach ($target in @($engine, $window, $cli)) {
            if (!(Test-Path -LiteralPath $target)) { continue }
            if ($target -eq $env:RUNNER_CLI) {
                # Windows keeps the calling executable open until this command returns.
                $env:RUNNER_DELETE = Join-Path $bin ([IO.Path]::GetRandomFileName())
                [IO.File]::Move($target, $env:RUNNER_DELETE)
                $after = 'Wait-Process -Id $env:RUNNER_PID -ErrorAction SilentlyContinue; Remove-Item -LiteralPath $env:RUNNER_DELETE'
                Start-Process -WindowStyle Hidden -FilePath (Join-Path $PSHOME 'powershell.exe') -ArgumentList '-NoProfile', '-NonInteractive', '-Command', $after
            } else {
                Remove-Item -LiteralPath $target
            }
        }
        Remove-Item -LiteralPath $marker
    }
    default { throw 'Unknown login action.' }
}
