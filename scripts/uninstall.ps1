# Remove a from-source install, on Windows: `voice stop` stops voice and
# takes it out of Task Scheduler, then the program goes, and the
# DirectML.dll beside it. Config, history, models and logs are left in
# place, and where they are is printed.
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File scripts\uninstall.ps1
#
# Windows PowerShell 5.1 must be able to run this, as scripts\install.ps1.

$bin = Join-Path $env:USERPROFILE '.local\bin'
$voice = Join-Path $bin 'voice.exe'
$installed = Test-Path $voice

if ($installed) {
    & $voice stop
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
}
# `voice stop` stops voice and deletes its one task. Then that task and the
# first build's two, one a part, are taken out by hand all the same, each
# with the file it was made from: with no program there is none to ask,
# and an older one knows only its own.
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$tasks = @{
    "voice $sid"        = 'task.xml'
    "voice say $sid"    = 'say.xml'
    "voice listen $sid" = 'listen.xml'
}
foreach ($task in $tasks.GetEnumerator()) {
    schtasks /End /TN $task.Key 2>&1 | Out-Null
    schtasks /Delete /TN $task.Key /F 2>&1 | Out-Null
    Remove-Item -LiteralPath (Join-Path $env:LOCALAPPDATA "voice\$($task.Value)") -ErrorAction SilentlyContinue
}

foreach ($file in $voice, (Join-Path $bin 'DirectML.dll')) {
    # voice, just stopped, holds its files a moment longer.
    for ($try = 1; (Test-Path $file); $try++) {
        try {
            Remove-Item -LiteralPath $file -Force -ErrorAction Stop
        } catch {
            if ($try -eq 20) {
                [Console]::Error.WriteLine("Could not remove ${file}: $($_.Exception.Message)")
                exit 1
            }
            Start-Sleep -Milliseconds 500
        }
    }
}
if ($installed) { "Removed $voice" }

'Kept:'
foreach ($dir in (Join-Path $env:USERPROFILE '.config\voice'), (Join-Path $env:USERPROFILE '.local\share\voice'), (Join-Path $env:LOCALAPPDATA 'voice')) {
    if (Test-Path $dir) { "  $dir" }
}
