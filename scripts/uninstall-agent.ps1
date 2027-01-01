# managez-agent uninstaller for Windows.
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
Stop and remove a managez-agent installation on Windows (launcher, cached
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
    $installRoot = Join-Path $env:ProgramData 'managez'
    $configDir = $installRoot
} else {
    $installRoot = Join-Path $env:LOCALAPPDATA 'managez'
    $configDir = Join-Path $env:APPDATA 'managez'
}
$binDir = Join-Path $installRoot 'bin'
$cacheDir = Join-Path $installRoot 'cache'
$configPath = Join-Path $configDir 'agent.json'

& schtasks.exe /End /TN 'managez-agent' 2>$null | Out-Null
& schtasks.exe /Delete /TN 'managez-agent' /F 2>$null | Out-Null

Get-Process -Name 'managez-agent' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue

Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $binDir 'managez-agent.cmd')
Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $binDir 'managez-launcher.ps1')
Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $binDir
Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $cacheDir
Remove-Item -Force -ErrorAction SilentlyContinue $configPath
Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $configDir
Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $installRoot

Write-Host "managez-agent ($Mode install) removed."
Write-Host 'Remove the machine entry in the lbirkert.com/managez UI if it is no longer needed.'
