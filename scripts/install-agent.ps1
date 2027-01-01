# managez-agent installer for Windows.
#
# The server embeds its URL into this script before serving it. Usage:
#   powershell -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((Invoke-RestMethod -UseBasicParsing 'https://managez.example.com/api/agent/install.ps1'))) -ApiKey 'KEY' -Mode 'system'"
#
# The installer tries to download a prebuilt GitHub release binary first. If
# none is available it downloads the server's agent source archive and builds
# the agent locally with Rust (binaries are never uploaded to the server).
param(
    [Alias('Token')]
    [string]$ApiKey = '',
    [ValidateSet('system', 'user', 'transient', 'transient-root')]
    [string]$Mode = 'system',
    [string]$Name = '',
    [string]$VncTarget = '',
    [string]$Binary = '',
    [string]$BinaryUrl = '',
    [switch]$Help
)

$Server = '{{SERVER_URL}}'

if ($Help) {
    Write-Host @'
Install and enroll the managez agent on Windows.

Options:
  -ApiKey KEY        Machine API key from the dashboard (required)
                     (-Token is accepted as an alias)
  -Mode MODE         system (default, Administrator, startup task),
                     user (non-admin, logon task), transient (test run;
                     no install or config, removed on stop) or transient-root
                     (transient as Administrator)
  -Name NAME         Optional friendly name for this machine
  -VncTarget ADDR    Local VNC server address (default: 127.0.0.1:5900)
  -Binary PATH       Use a local managez-agent.exe instead of downloading/building
  -BinaryUrl URL     Download the binary from a custom URL

The server URL is embedded in this script automatically.
'@
    exit 0
}

$ErrorActionPreference = 'Stop'

function Fail([string]$Message) {
    Write-Error $Message
    exit 1
}

function Test-IsAdmin {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function PsQuote([string]$Value) {
    return "'" + $Value.Replace("'", "''") + "'"
}

if ([string]::IsNullOrWhiteSpace($ApiKey)) {
    Fail '-ApiKey is required'
}
if ([string]::IsNullOrWhiteSpace($Server) -or $Server.Contains('{')) {
    Fail 'this installer must be downloaded from a managez server'
}
if (($Mode -eq 'system' -or $Mode -eq 'transient-root') -and -not (Test-IsAdmin)) {
    Fail "-Mode $Mode must run from an Administrator PowerShell"
}
$Server = $Server.TrimEnd('/')

$rawArch = $env:PROCESSOR_ARCHITECTURE
if (-not [string]::IsNullOrWhiteSpace($env:PROCESSOR_ARCHITEW6432)) {
    $rawArch = $env:PROCESSOR_ARCHITEW6432
}
switch -Regex ($rawArch) {
    '^(AMD64|x86_64)$' { $arch = 'x86_64' }
    '^ARM64$' { $arch = 'aarch64' }
    default { Fail "unsupported Windows architecture: $rawArch" }
}
$fullTarget = "windows-$arch"
if ($fullTarget -ne 'windows-x86_64' -and $fullTarget -ne 'windows-aarch64') {
    Fail "unsupported Windows platform: $fullTarget"
}

if ($Mode -eq 'system') {
    $installRoot = Join-Path $env:ProgramData 'managez'
    $configDir = $installRoot
} else {
    $installRoot = Join-Path $env:LOCALAPPDATA 'managez'
    $configDir = Join-Path $env:APPDATA 'managez'
}
$binDir = Join-Path $installRoot 'bin'
$launcherCmd = Join-Path $binDir 'managez-agent.cmd'
$launcherPs1 = Join-Path $binDir 'managez-launcher.ps1'
$configPath = Join-Path $configDir 'agent.json'

$releaseBase = if ($env:MANAGEZ_RELEASE_BASE_URL) { $env:MANAGEZ_RELEASE_BASE_URL } else { 'https://github.com/lbirkert/managez/releases/download' }

$workDir = Join-Path ([IO.Path]::GetTempPath()) ("managez-agent-install-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $workDir | Out-Null

function Try-Download([string]$Url, [string]$Destination) {
    Remove-Item -Force -ErrorAction SilentlyContinue $Destination
    try {
        Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $Destination -TimeoutSec 120 | Out-Null
        if ((Test-Path $Destination) -and ((Get-Item $Destination).Length -gt 0)) {
            return $true
        }
    } catch {
    }
    Remove-Item -Force -ErrorAction SilentlyContinue $Destination
    return $false
}

function Test-BinaryVersion([string]$Path, [string]$Expected) {
    try {
        $output = (& $Path --version 2>$null | Out-String)
        return $output.Contains($Expected)
    } catch {
        return $false
    }
}

function Build-FromServerSource([string]$Destination, [string]$WorkRoot, [string]$Version) {
    $cargo = Get-Command cargo -ErrorAction SilentlyContinue
    if (-not $cargo) {
        return $false
    }
    Write-Host "No prebuilt managez-agent for $fullTarget v$Version; compiling the server source archive locally with Rust..."
    $archive = Join-Path $WorkRoot 'source.zip'
    if (-not (Try-Download "$Server/api/agent/source.zip" $archive)) {
        return $false
    }
    $srcDir = Join-Path $WorkRoot 'src'
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $srcDir
    New-Item -ItemType Directory -Force -Path $srcDir | Out-Null
    try {
        Expand-Archive -Path $archive -DestinationPath $srcDir -Force
    } catch {
        return $false
    }
    $buildTarget = Join-Path $WorkRoot 'cargo-target'
    $env:CARGO_TARGET_DIR = $buildTarget
    $env:MANAGEZ_BUILD_VERSION = $Version
    try {
        & cargo build --quiet --release --manifest-path (Join-Path $srcDir 'Cargo.toml') -p managez-agent
        $built = Join-Path $buildTarget 'release\managez-agent.exe'
        if ($LASTEXITCODE -eq 0 -and (Test-Path $built)) {
            Copy-Item -Force $built $Destination
            if (Test-BinaryVersion $Destination $Version) {
                return $true
            }
            Remove-Item -Force -ErrorAction SilentlyContinue $Destination
        }
    } catch {
    }
    return $false
}

try {
    try {
        $version = (Invoke-WebRequest -UseBasicParsing -Uri "$Server/api/agent/version/$fullTarget" -TimeoutSec 30).Content.ToString().Trim()
    } catch {
        Fail "could not determine the agent version from $Server"
    }
    if ($version -notmatch '^[0-9A-Za-z._+-]+$') {
        Fail "invalid agent version returned by server: $version"
    }

    $tmpBin = Join-Path $workDir 'managez-agent.exe'

    if ($Binary) {
        if (-not (Test-Path $Binary)) {
            Fail "binary not found: $Binary"
        }
        Copy-Item -Force $Binary $tmpBin
    } elseif ($BinaryUrl) {
        if (-not (Try-Download $BinaryUrl $tmpBin)) {
            Fail "failed to download agent from $BinaryUrl"
        }
    } else {
        $downloaded = $false
        $releaseVersion = $version.Split('+')[0]
        if (-not [string]::IsNullOrWhiteSpace($releaseBase)) {
            foreach ($base in @("$($releaseBase.TrimEnd('/'))/v$releaseVersion", "$($releaseBase.TrimEnd('/'))/main-nightly")) {
                foreach ($asset in @("managez-agent-$fullTarget.exe", "managez-agent-$fullTarget")) {
                    if (Try-Download "$base/$asset" $tmpBin) {
                        if (Test-BinaryVersion $tmpBin $version) {
                            Write-Host "Downloaded managez-agent $version ($fullTarget) from release."
                            $downloaded = $true
                            break
                        }
                        Remove-Item -Force -ErrorAction SilentlyContinue $tmpBin
                    }
                }
                if ($downloaded) { break }
            }
        }

        if (-not $downloaded) {
            $downloaded = Build-FromServerSource $tmpBin $workDir $version
        }
        if (-not $downloaded) {
            Fail 'could not obtain a managez-agent binary. Install Rust (https://rustup.rs), or pass -Binary PATH.'
        }
    }

    if ($Mode -eq 'transient' -or $Mode -eq 'transient-root') {
        Write-Host 'Starting transient managez-agent (no config or files are kept)...'
        $transientArgs = @('transient', '--server', $Server, '--api-key', $ApiKey)
        if ($Name) { $transientArgs += @('--name', $Name) }
        if ($VncTarget) { $transientArgs += @('--vnc-target', $VncTarget) }
        & $tmpBin @transientArgs
        $transientExit = $LASTEXITCODE
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $workDir
        exit $transientExit
    }

    New-Item -ItemType Directory -Force -Path $configDir | Out-Null

    Write-Host "Enrolling agent with $Server..."
    $enrollArgs = @('enroll', '--server', $Server, '--api-key', $ApiKey, '--config', $configPath)
    if ($Name) { $enrollArgs += @('--name', $Name) }
    if ($VncTarget) { $enrollArgs += @('--vnc-target', $VncTarget) }
    & $tmpBin @enrollArgs
    if ($LASTEXITCODE -ne 0) {
        Fail 'agent enrollment failed'
    }
} finally {
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $workDir
}

$launcherTemplate = @'
$ErrorActionPreference = 'Stop'
$ServerUrl = __SERVER__
$Target = __TARGET__
$ConfigPath = __CONFIG__
$ReleaseBase = __RELEASE__

$agentArgs = $args
if ($agentArgs.Count -eq 0) {
    $agentArgs = @('run', '--config', $ConfigPath)
}

function Try-Download([string]$Url, [string]$Destination) {
    Remove-Item -Force -ErrorAction SilentlyContinue $Destination
    try {
        Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $Destination -TimeoutSec 120 | Out-Null
        if ((Test-Path $Destination) -and ((Get-Item $Destination).Length -gt 0)) {
            return $true
        }
    } catch {
    }
    Remove-Item -Force -ErrorAction SilentlyContinue $Destination
    return $false
}

function Test-BinaryVersion([string]$Path, [string]$Expected) {
    try {
        $output = (& $Path --version 2>$null | Out-String)
        return $output.Contains($Expected)
    } catch {
        return $false
    }
}

while ($true) {
    $WorkDir = Join-Path ([IO.Path]::GetTempPath()) ('managez-agent-run-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force -Path $WorkDir | Out-Null
    $agentExit = 1
    try {
        $version = ''
        try {
            $version = (Invoke-WebRequest -UseBasicParsing -Uri "$ServerUrl/api/agent/version/$Target" -TimeoutSec 15).Content.ToString().Trim()
        } catch {
        }
        if ($version -notmatch '^[0-9A-Za-z._+-]+$') {
            $version = ''
        }
        if (-not $version) {
            Write-Error "managez-agent: could not determine agent version from $ServerUrl"
            $agentExit = 1
            break
        }

        $bin = Join-Path $WorkDir "managez-agent-$Target-$version.exe"
        $downloaded = $false
        $releaseVersion = $version.Split('+')[0]
        if ($ReleaseBase) {
            foreach ($base in @("$($ReleaseBase.TrimEnd('/'))/v$releaseVersion", "$($ReleaseBase.TrimEnd('/'))/main-nightly")) {
                foreach ($asset in @("managez-agent-$Target.exe", "managez-agent-$Target")) {
                    if (Try-Download "$base/$asset" $bin) {
                        if (Test-BinaryVersion $bin $version) {
                            $downloaded = $true
                            break
                        }
                        Remove-Item -Force -ErrorAction SilentlyContinue $bin
                    }
                }
                if ($downloaded) { break }
            }
        }
        if (-not $downloaded) {
            $cargo = Get-Command cargo -ErrorAction SilentlyContinue
            if ($cargo) {
                $archive = Join-Path $WorkDir 'source.zip'
                if (Try-Download "$ServerUrl/api/agent/source.zip" $archive) {
                    $src = Join-Path $WorkDir 'src'
                    New-Item -ItemType Directory -Force -Path $src | Out-Null
                    try {
                        Expand-Archive -Path $archive -DestinationPath $src -Force
                        $buildTarget = Join-Path $WorkDir 'cargo-target'
                        $env:CARGO_TARGET_DIR = $buildTarget
                        $env:MANAGEZ_BUILD_VERSION = $version
                        & cargo build --quiet --release --manifest-path (Join-Path $src 'Cargo.toml') -p managez-agent 2>$null
                        $built = Join-Path $buildTarget 'release\managez-agent.exe'
                        if ($LASTEXITCODE -eq 0 -and (Test-Path $built)) {
                            Copy-Item -Force $built $bin
                            if (Test-BinaryVersion $bin $version) {
                                $downloaded = $true
                            } else {
                                Remove-Item -Force -ErrorAction SilentlyContinue $bin
                            }
                        }
                    } catch {
                    }
                }
            }
        }
        if (-not $downloaded) {
            Write-Error "managez-agent: failed to obtain agent $version for $Target from $ServerUrl"
            $agentExit = 1
            break
        }
        $env:MANAGEZ_AGENT_LAUNCHER = '1'
        & $bin @agentArgs
        $agentExit = $LASTEXITCODE
    } finally {
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $WorkDir
    }
    if ($agentExit -eq 75) {
        Write-Host 'managez-agent: update requested; fetching a fresh agent binary...'
        continue
    }
    exit $agentExit
}
exit $agentExit
'@

$launcherContent = $launcherTemplate.
    Replace('__SERVER__', (PsQuote $Server)).
    Replace('__TARGET__', (PsQuote $fullTarget)).
    Replace('__CONFIG__', (PsQuote $configPath)).
    Replace('__RELEASE__', (PsQuote $releaseBase))

New-Item -ItemType Directory -Force -Path $binDir | Out-Null
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[IO.File]::WriteAllText($launcherPs1, $launcherContent, $utf8NoBom)

$cmdContent = "@echo off`r`npowershell.exe -NoProfile -ExecutionPolicy Bypass -File `"%~dp0managez-launcher.ps1`" %*`r`n"
[IO.File]::WriteAllText($launcherCmd, $cmdContent, (New-Object System.Text.ASCIIEncoding))

$taskCommand = "`"$launcherCmd`" run"
if ($Mode -eq 'system') {
    & schtasks.exe /Create /TN 'managez-agent' /TR $taskCommand /SC ONSTART /RU SYSTEM /RL HIGHEST /F | Out-Null
    if ($LASTEXITCODE -ne 0) { Fail 'failed to create the Windows startup task' }
    & schtasks.exe /Run /TN 'managez-agent' | Out-Null
    Write-Host 'managez-agent is installed, enrolled, and running as a Windows startup task (SYSTEM).'
    Write-Host 'Logs: Event Viewer / Task Scheduler (task "managez-agent")'
} else {
    & schtasks.exe /Create /TN 'managez-agent' /TR $taskCommand /SC ONLOGON /F | Out-Null
    if ($LASTEXITCODE -ne 0) { Fail 'failed to create the Windows logon task' }
    & schtasks.exe /Run /TN 'managez-agent' | Out-Null
    Write-Host 'managez-agent is installed, enrolled, and running as a Windows logon task.'
}
