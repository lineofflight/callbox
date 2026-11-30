# Install callbox for this user, on Windows 11: what scripts/install.sh is on
# a Mac.
#
# Checks that what the build needs is here, and says what is not and how
# to get it: it installs none of that itself. Then builds the release for
# this machine, copies callbox.exe and the DirectML.dll it loads to
# %USERPROFILE%\.local\bin, and (unless --no-start) has callbox register
# itself with Task Scheduler and start.
#
# Run again, it updates. Windows will not replace the file of a running
# program, so a running callbox is stopped once the new build is ready, and
# started again after. A build that fails leaves it running.
#
# Usage, from an ordinary terminal: nothing here needs an administrator,
# and a callbox started by one can only be uninstalled by one.
#   powershell -ExecutionPolicy Bypass -File scripts\install.ps1 [--no-start]
#
# -ExecutionPolicy Bypass, for this one run, because Windows does not run
# scripts as it comes. Windows PowerShell 5.1, which every Windows has,
# must be able to run this: so nothing newer, and ASCII only, which it
# reads the same whatever the file's encoding is taken for.

$start = $true
foreach ($arg in $args) {
    if ($arg -eq '--no-start') {
        $start = $false
    } else {
        [Console]::Error.WriteLine('usage: scripts\install.ps1 [--no-start]')
        exit 1
    }
}

Set-Location (Split-Path -Parent $PSScriptRoot)

$bin = Join-Path $env:USERPROFILE '.local\bin'
$logs = Join-Path $env:LOCALAPPDATA 'callbox\logs'

# The machine's own architecture, not this PowerShell's: an x64 one runs
# on ARM64 too, and would build a callbox that is emulated ever after.
$machine = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment').PROCESSOR_ARCHITECTURE
if ($machine -eq 'ARM64') {
    $target = 'aarch64-pc-windows-msvc'
    $arch = 'arm64'
    $msvc = 'ARM64/ARM64EC'
    $tools = 'Microsoft.VisualStudio.Component.VC.Tools.ARM64'
} elseif ($machine -eq 'AMD64') {
    $target = 'x86_64-pc-windows-msvc'
    $arch = 'x64'
    $msvc = 'x64/x86'
    $tools = 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64'
} else {
    [Console]::Error.WriteLine("callbox builds for Windows on ARM64 and on x64; this machine is $machine.")
    exit 1
}

# Visual Studio, or its Build Tools alone: vswhere is where every one of
# them puts it.
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vs = $null
if (Test-Path $vswhere) {
    $vs = & $vswhere -latest -products * -property installationPath | Select-Object -First 1
}

# Visual Studio's own clang is on no PATH but that of its developer
# prompts: on ARM64, where ring and aws-lc compile their C with it, put it
# on this one, ahead of any other.
if ($vs -and $arch -eq 'arm64') {
    $llvm = "$vs\VC\Tools\Llvm\arm64\bin"
    if (Test-Path $llvm) { $env:PATH = "$llvm;$env:PATH" }
}

function Have($program) { [bool](Get-Command $program -ErrorAction SilentlyContinue) }

$missing = @()

if (Have cargo) {
    # A Rust for another architecture builds a callbox for that one.
    $rust = "$(& rustc -vV | Where-Object { $_ -like 'host: *' })" -replace '^host: ', ''
    if (-not $rust) {
        $missing += 'A Rust toolchain. rustup is here and has none:'
        $missing += '    rustup default stable'
    } elseif ($rust -ne $target) {
        $missing += "Rust for this machine. The one here builds for $rust. Get this machine's:"
        $missing += "    rustup default stable-$target"
    }
} else {
    $missing += 'Rust. Get it, then open a new terminal:'
    $missing += '    winget install Rustlang.Rustup'
}

# Each component by the name Visual Studio Installer gives it, and the
# name its command line takes.
$kits = (Get-ItemProperty 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows Kits\Installed Roots' -ErrorAction SilentlyContinue).KitsRoot10
$components = @(
    @{
        Name = "MSVC v143 - VS 2022 C++ $msvc build tools (Latest)"
        Id   = $tools
        Here = $vs -and (Test-Path "$vs\VC\Tools\MSVC\*\lib\$arch\msvcrt.lib")
    },
    @{
        Name = 'Windows 11 SDK'
        Id   = 'Microsoft.VisualStudio.Component.Windows11SDK.26100'
        Here = $kits -and (Test-Path "$kits\Lib\*\um\$arch\kernel32.lib")
    }
)
if ($arch -eq 'arm64') {
    # ring and aws-lc compile their C with clang on ARM64, not MSVC.
    $components += @{
        Name = 'C++ Clang Compiler for Windows'
        Id   = 'Microsoft.VisualStudio.Component.VC.Llvm.Clang'
        Here = (Have clang) -and (Have clang-cl)
    }
}
$lacking = @($components | Where-Object { -not $_.Here })
# With no Visual Studio, all of them, whatever else is on this machine:
# the one command then installs the same on every one.
if (-not $vs) { $lacking = $components }
$adds = '--add ' + (($lacking | ForEach-Object { $_.Id }) -join ' --add ')
if (-not $vs) {
    $missing += 'Visual Studio Build Tools 2022, with Desktop development with C++ and these components:'
    $lacking | ForEach-Object { $missing += "    $($_.Name)" }
    $missing += 'Get it:'
    $missing += "    winget install Microsoft.VisualStudio.2022.BuildTools --override `"--passive --wait --add Microsoft.VisualStudio.Workload.VCTools $adds`""
} elseif ($lacking) {
    $missing += "These components of Visual Studio, which is at $vs`:"
    $lacking | ForEach-Object { $missing += "    $($_.Name)" }
    $missing += 'Add them in Visual Studio Installer, under Modify, or:'
    $missing += "    & `"$(Join-Path (Split-Path -Parent $vswhere) 'setup.exe')`" modify --installPath `"$vs`" --passive $adds"
}

if ($missing) {
    [Console]::Error.WriteLine('callbox cannot be built here yet. Missing:')
    $missing | ForEach-Object { [Console]::Error.WriteLine("  $_") }
    exit 1
}

'Building callbox (release)...'
& cargo build --release
if ($LASTEXITCODE) { exit $LASTEXITCODE }

$built = Join-Path (Get-Location) 'target\release'
$callbox = Join-Path $built 'callbox.exe'
$installed = Join-Path $bin 'callbox.exe'

# The daemon, running, answers with its status; `callbox stop` then stops it
# and deletes its task, which `callbox start` makes again below.
$running = "$(& $callbox status --json)" -match '"daemon": \{'
if ($running) {
    'callbox is running; stopping it to replace it.'
    & $callbox stop
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
}

New-Item -ItemType Directory -Force $bin | Out-Null
foreach ($file in 'callbox.exe', 'DirectML.dll') {
    # callbox, just stopped, holds its files a moment longer.
    for ($try = 1; ; $try++) {
        try {
            Copy-Item -LiteralPath (Join-Path $built $file) -Destination (Join-Path $bin $file) -Force -ErrorAction Stop
            break
        } catch {
            if ($try -eq 20) {
                [Console]::Error.WriteLine("Could not replace $(Join-Path $bin $file): $($_.Exception.Message)")
                [Console]::Error.WriteLine('If callbox is still running from it, stop it and run this again.')
                exit 1
            }
            Start-Sleep -Milliseconds 500
        }
    }
}

if ($start) {
    & $installed start
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
} else {
    '--no-start: installed {0}. Run `callbox start` to register callbox with Task Scheduler and start it.' -f $installed
    if ($running) { 'What was running is stopped.' }
}

# This terminal's PATH, and the one new terminals will get.
$paths = "$env:PATH;$([Environment]::GetEnvironmentVariable('Path', 'User'))" -split ';' | ForEach-Object { $_.TrimEnd('\') }
if ($paths -notcontains $bin) {
    ''
    "$bin is not on your PATH, so ``callbox`` alone is not found yet. To put it there, for new terminals:"
    "    [Environment]::SetEnvironmentVariable('Path', [Environment]::GetEnvironmentVariable('Path', 'User') + ';$bin', 'User')"
}

''
'For dictation, run `callbox dictation on`: it fetches dictation''s model, about 0.7 GB.'
"Logs: $logs"
