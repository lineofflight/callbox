# Remove a from-source install, on Windows: `callbox stop` stops callbox and
# takes it out of Task Scheduler, then the program goes, and the
# DirectML.dll beside it. Config, history, models and logs are left in
# place, and where they are is printed.
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File scripts\uninstall.ps1
#
# Windows PowerShell 5.1 must be able to run this, as scripts\install.ps1.

$bin = Join-Path $env:USERPROFILE '.local\bin'
$callbox = Join-Path $bin 'callbox.exe'
$installed = Test-Path $callbox

if ($installed) {
    & $callbox stop
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
}
# `callbox stop` stops callbox and deletes its one task. Then the task is
# taken out by hand all the same, with the file it was made from: with no
# program there is none to ask.
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$task = "callbox $sid"
schtasks /End /TN $task 2>&1 | Out-Null
schtasks /Delete /TN $task /F 2>&1 | Out-Null
Remove-Item -LiteralPath (Join-Path $env:LOCALAPPDATA 'callbox\task.xml') -ErrorAction SilentlyContinue

foreach ($file in $callbox, (Join-Path $bin 'DirectML.dll')) {
    # callbox, just stopped, holds its files a moment longer.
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
if ($installed) { "Removed $callbox" }

'Kept:'
foreach ($dir in (Join-Path $env:USERPROFILE '.config\callbox'), (Join-Path $env:USERPROFILE '.local\share\callbox'), (Join-Path $env:LOCALAPPDATA 'callbox')) {
    if (Test-Path $dir) { "  $dir" }
}
