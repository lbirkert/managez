# mangez-agent uninstaller for Windows.
#
# Options:
#   -Mode auto|system|user   Which install to remove (default: auto = Administrator -> system, otherwise user)
#   -Help                    Show this help
param(
    [ValidateSet('auto', 'system', 'user')]
    [string]$Mode = 'auto',
    [switch]$Help
)

if ($Help) {
    Write-Host @'
Stop and remove a mangez-agent installation on Windows (launcher, cached
agents, config, and scheduled task).

Options:
  -Mode MODE   Which installation to remove:
                 system  Administrator startup task (ProgramData)
                 user    non-root logon task (LocalAppData/AppData)
                 auto    system when run as Administrator, otherwise user (default)
  -Help        Show this help
'@
    exit 0
}

$ErrorActionPreference = 'Stop'

function Test-IsAdmin {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

if ($Mode -eq 'auto') {
    if (Test-IsAdmin) { $Mode = 'system' } else { $Mode = 'user' }
}

if ($Mode -eq 'system') {
    if (-not (Test-IsAdmin)) {
        Write-Error '-Mode system must run from an Administrator PowerShell'
        exit 1
    }
    $installRoot = Join-Path $env:ProgramData 'mangez'
    $configDir = $installRoot
} else {
    $installRoot = Join-Path $env:LOCALAPPDATA 'mangez'
    $configDir = Join-Path $env:APPDATA 'mangez'
}
$binDir = Join-Path $installRoot 'bin'
$cacheDir = Join-Path $installRoot 'cache'
$configPath = Join-Path $configDir 'agent.json'

& schtasks.exe /End /TN 'mangez-agent' 2>$null | Out-Null
& schtasks.exe /Delete /TN 'mangez-agent' /F 2>$null | Out-Null

Get-Process -Name 'mangez-agent' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue

Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $binDir 'mangez-agent.cmd')
Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $binDir 'mangez-launcher.ps1')
Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $binDir
Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $cacheDir
Remove-Item -Force -ErrorAction SilentlyContinue $configPath
Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $configDir
Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $installRoot

Write-Host "mangez-agent ($Mode install) removed."
Write-Host 'Remove the machine entry in the mangez UI if it is no longer needed.'
