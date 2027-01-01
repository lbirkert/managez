# managez-server installer for Windows x86_64.
#
# Downloads a prebuilt managez-server bundle (including the static web UI),
# installs it under Program Files, writes a .env configuration file, and
# registers a startup scheduled task that keeps the server running.
#
# Requirements:
#   - Windows PowerShell 5.1+ or PowerShell 7+, run as Administrator.
#   - A PostgreSQL connection string via -DatabaseUrl or $env:DATABASE_URL.
param(
    [string]$Version = "",
    [string]$Archive = "",
    [string]$PublicUrl = "",
    [string]$DatabaseUrl = "",
    [string]$BindAddr = "",
    [string]$Prefix = "$env:ProgramFiles\managez",
    [switch]$NoService,
    [switch]$Update,
    [switch]$Help
)

$ErrorActionPreference = "Stop"

if ($Help) {
    @"
Install or upgrade the lbirkert.com/managez server on Windows x86_64.

Usage:
  install-server.ps1 [options]

Options:
  -Version VERSION     Release tag or version to install (e.g. 0.1.0, v0.1.0,
                       or main-nightly). Defaults to the latest GitHub release.
  -Archive PATH        Install from a local managez-server-windows-x86_64.zip.
  -PublicUrl URL       Public URL where users and agents reach the server
                       (default: http://localhost:8080, or keep existing).
  -DatabaseUrl URL     PostgreSQL connection string, e.g.
                       postgres://managez:password@localhost:5432/managez.
                       Required unless already present in .env or DATABASE_URL.
  -BindAddr ADDR       Listen address (default: 0.0.0.0:8080).
  -Prefix DIR          Install directory (default: %ProgramFiles%\managez).
  -NoService           Do not register/start the scheduled task.
  -Update              Update an existing installation, preserving .env values.
  -Help                Show this help.

Environment:
  MANAGEZ_RELEASE_BASE_URL  Override the GitHub releases download base URL.
  DATABASE_URL              Used when -DatabaseUrl is omitted.
"@
    exit 0
}

function Fail([string]$Message) {
    Write-Error $Message
    exit 1
}

function Read-EnvFile([string]$Path) {
    $values = @{}
    if (Test-Path -LiteralPath $Path) {
        foreach ($line in Get-Content -LiteralPath $Path) {
            if ($line -match '^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*)$') {
                $value = $Matches[2].Trim()
                if ($value.Length -ge 2 -and (($value.StartsWith('"') -and $value.EndsWith('"')) -or ($value.StartsWith("'") -and $value.EndsWith("'")))) {
                    $value = $value.Substring(1, $value.Length - 2)
                }
                $values[$Matches[1]] = $value
            }
        }
    }
    return $values
}

$releaseBase = if ($env:MANAGEZ_RELEASE_BASE_URL) {
    $env:MANAGEZ_RELEASE_BASE_URL.TrimEnd('/')
} else {
    "https://github.com/lbirkert/managez/releases/download"
}

$envFile = Join-Path $Prefix ".env"
if ($Update -and -not (Test-Path -LiteralPath (Join-Path $Prefix "managez-server.exe")) -and -not (Test-Path -LiteralPath $envFile)) {
    Fail "no existing installation found under $Prefix"
}

if ($Version) {
    $trimmed = $Version.Trim()
    $tag = if ($trimmed.StartsWith("v") -or $trimmed -eq "main-nightly") { $trimmed } else { "v$trimmed" }
} else {
    try {
        $release = Invoke-RestMethod -UseBasicParsing -Uri "https://api.github.com/repos/lbirkert/managez/releases/latest" -Headers @{ "User-Agent" = "managez-installer" }
        $tag = $release.tag_name
    } catch {
        Fail "could not determine latest release: $($_.Exception.Message). Specify -Version."
    }
}

$workDir = Join-Path ([IO.Path]::GetTempPath()) ("managez-install-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $workDir | Out-Null

try {
    $zipPath = if ($Archive) { $Archive } else { Join-Path $workDir "managez-server-windows-x86_64.zip" }
    if (-not $Archive) {
        $url = "$releaseBase/$tag/managez-server-windows-x86_64.zip"
        Write-Host "==> Downloading $url"
        try {
            Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $zipPath
        } catch {
            Fail "failed to download $url`: $($_.Exception.Message)"
        }
    } elseif (-not (Test-Path -LiteralPath $zipPath)) {
        Fail "archive not found: $zipPath"
    }

    $extractDir = Join-Path $workDir "extract"
    Expand-Archive -LiteralPath $zipPath -DestinationPath $extractDir -Force
    $sourceExe = Join-Path $extractDir "managez-server.exe"
    $sourceWeb = Join-Path $extractDir "web"
    if (-not (Test-Path -LiteralPath $sourceExe)) {
        Fail "archive does not contain managez-server.exe"
    }
    if (-not (Test-Path -LiteralPath (Join-Path $sourceWeb "index.html"))) {
        Fail "archive does not contain web/index.html"
    }

    $existingEnv = Read-EnvFile $envFile
    $envMap = @{}
    foreach ($key in $existingEnv.Keys) { $envMap[$key] = $existingEnv[$key] }

    if ($DatabaseUrl) {
        $envMap["DATABASE_URL"] = $DatabaseUrl
    } elseif ($env.DATABASE_URL -and -not $envMap["DATABASE_URL"]) {
        $envMap["DATABASE_URL"] = $env.DATABASE_URL
    }
    if (-not $envMap["DATABASE_URL"]) {
        Fail "DATABASE_URL is required. Pass -DatabaseUrl 'postgres://user:password@host:5432/managez'."
    }
    if ($PublicUrl) {
        $envMap["PUBLIC_URL"] = $PublicUrl.TrimEnd('/')
    } elseif (-not $envMap["PUBLIC_URL"]) {
        $envMap["PUBLIC_URL"] = "http://localhost:8080"
    }
    if ($BindAddr) {
        $envMap["BIND_ADDR"] = $BindAddr
    } elseif (-not $envMap["BIND_ADDR"]) {
        $envMap["BIND_ADDR"] = "0.0.0.0:8080"
    }
    if (-not $envMap["SESSION_TTL_DAYS"]) {
        $envMap["SESSION_TTL_DAYS"] = "14"
    }
    if (-not $envMap["ALLOWED_ORIGINS"]) {
        $envMap["ALLOWED_ORIGINS"] = $envMap["PUBLIC_URL"]
    }
    if (-not $envMap["COOKIE_SECURE"]) {
        $envMap["COOKIE_SECURE"] = if ($envMap["PUBLIC_URL"].StartsWith("https://")) { "true" } else { "false" }
    }
    $envMap["WEB_DIR"] = Join-Path $Prefix "web"

    if (-not $NoService -and -not $Update) {
        $principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
        if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
            Fail "installing the scheduled task requires Administrator. Run PowerShell as Administrator or pass -NoService."
        }
    }
    if (-not (Test-Path -LiteralPath $Prefix)) {
        try {
            New-Item -ItemType Directory -Force -Path $Prefix | Out-Null
        } catch {
            Fail "could not create $Prefix`: $($_.Exception.Message). Run as Administrator or pass a writable -Prefix."
        }
    }

    if (Get-ScheduledTask -TaskName "managez-server" -ErrorAction SilentlyContinue) {
        Write-Host "==> Stopping existing managez-server task"
        Stop-ScheduledTask -TaskName "managez-server" -ErrorAction SilentlyContinue
    }
    Get-Process -Name "managez-server" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue

    Copy-Item -LiteralPath $sourceExe -Destination (Join-Path $Prefix "managez-server.exe") -Force
    $targetWeb = Join-Path $Prefix "web"
    if (Test-Path -LiteralPath $targetWeb) {
        Remove-Item -LiteralPath $targetWeb -Recurse -Force
    }
    Copy-Item -LiteralPath $sourceWeb -Destination $targetWeb -Recurse -Force
    foreach ($extra in @("LICENSE", "README.md")) {
        $item = Join-Path $extractDir $extra
        if (Test-Path -LiteralPath $item) {
            Copy-Item -LiteralPath $item -Destination (Join-Path $Prefix $extra) -Force
        }
    }

    $envLines = foreach ($key in ($envMap.Keys | Sort-Object)) {
        "$key=$($envMap[$key])"
    }
    Set-Content -LiteralPath $envFile -Value $envLines -Encoding ASCII

    $launcher = @'
$ErrorActionPreference = "Stop"
$envFile = Join-Path $PSScriptRoot ".env"
if (Test-Path -LiteralPath $envFile) {
    foreach ($line in Get-Content -LiteralPath $envFile) {
        if ($line -match '^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*)$') {
            [Environment]::SetEnvironmentVariable($Matches[1], $Matches[2], "Process")
        }
    }
}
& (Join-Path $PSScriptRoot "managez-server.exe")
exit $LASTEXITCODE
'@
    Set-Content -LiteralPath (Join-Path $Prefix "managez-server-launcher.ps1") -Value $launcher -Encoding ASCII

    if ($NoService) {
        Write-Host "==> Installed managez-server $tag to $Prefix"
        Write-Host "Start it manually with:"
        Write-Host "  powershell -NoProfile -ExecutionPolicy Bypass -File `"$(Join-Path $Prefix 'managez-server-launcher.ps1')`""
    } else {
        Write-Host "==> Registering managez-server scheduled task"
        $action = New-ScheduledTaskAction -Execute "powershell.exe" -Argument "-NoProfile -ExecutionPolicy Bypass -File `"$(Join-Path $Prefix 'managez-server-launcher.ps1')`"" -WorkingDirectory $Prefix
        $trigger = New-ScheduledTaskTrigger -AtStartup
        $taskPrincipal = New-ScheduledTaskPrincipal -UserId "SYSTEM" -LogonType ServiceAccount -RunLevel Highest
        $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) -ExecutionTimeLimit ([TimeSpan]::Zero)
        Register-ScheduledTask -TaskName "managez-server" -Action $action -Trigger $trigger -Principal $taskPrincipal -Settings $settings -Force | Out-Null
        Start-ScheduledTask -TaskName "managez-server"
        Write-Host "==> Installed and started managez-server $tag at $envMap['PUBLIC_URL']"
    }
} finally {
    if (Test-Path -LiteralPath $workDir) {
        Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
