# mangez-agent installer for Windows.
#
# Usage (from PowerShell or cmd):
#   powershell -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((Invoke-RestMethod -UseBasicParsing 'https://mangez.example.com/api/agent/install.ps1'))) -Server 'https://mangez.example.com' -Token 'TOKEN' -Target 'windows' -Mode 'system'"
#
# The installer tries to download a prebuilt agent binary first (server binary
# endpoint or GitHub release). If none is available it builds the agent locally with
# Rust (the binary is never uploaded to the server).
param(
    [string]$Server = '',
    [string]$Token = '',
    [string]$Target = 'windows',
    [ValidateSet('system', 'user', 'transient', 'transient-root')]
    [string]$Mode = 'system',
    [string]$Name = '',
    [string]$VncTarget = '',
    [string]$Binary = '',
    [string]$BinaryUrl = '',
    [string]$SourceDir = '',
    [switch]$Help
)

if ($Help) {
    Write-Host @'
Install and enroll the mangez agent on Windows.

Options:
  -Server URL        Base URL of the mangez server (required)
  -Token TOKEN       One-time enrollment token (required)
  -Target OS         Destination machine OS (windows); architecture is detected automatically
  -Mode MODE         system (default, Administrator, startup task),
                     user (non-admin, logon task), transient (test run;
                     no install or config, removed on stop) or transient-root
                     (transient as Administrator)
  -Name NAME         Optional friendly name for this machine
  -VncTarget ADDR    Local VNC server address (default: 127.0.0.1:5900)
  -Binary PATH       Use a local mangez-agent.exe instead of downloading/building
  -BinaryUrl URL     Download the binary from a custom URL
  -SourceDir PATH    Build locally from a mangez git checkout (fresh, no cache)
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

if ([string]::IsNullOrWhiteSpace($Server) -or [string]::IsNullOrWhiteSpace($Token)) {
    Fail '-Server and -Token are required'
}
if ($Target -ne 'windows') {
    Fail "invalid -Target: $Target (expected windows)"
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
    $installRoot = Join-Path $env:ProgramData 'mangez'
    $configDir = $installRoot
} else {
    $installRoot = Join-Path $env:LOCALAPPDATA 'mangez'
    $configDir = Join-Path $env:APPDATA 'mangez'
}
$binDir = Join-Path $installRoot 'bin'
$launcherCmd = Join-Path $binDir 'mangez-agent.cmd'
$launcherPs1 = Join-Path $binDir 'mangez-launcher.ps1'
$configPath = Join-Path $configDir 'agent.json'

$repoUrl = if ($env:MANGEZ_REPO_URL) { $env:MANGEZ_REPO_URL } else { 'https://github.com/lbirkert/mangez.git' }
$releaseBase = if ($env:MANGEZ_RELEASE_BASE_URL) { $env:MANGEZ_RELEASE_BASE_URL } else { 'https://github.com/lbirkert/mangez/releases/download' }

$workDir = Join-Path ([IO.Path]::GetTempPath()) ("mangez-agent-install-" + [guid]::NewGuid().ToString('N'))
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

try {
    try {
        $version = (Invoke-WebRequest -UseBasicParsing -Uri "$Server/api/agent/version/$fullTarget" -TimeoutSec 30).Content.ToString().Trim()
    } catch {
        Fail "could not determine the agent version from $Server"
    }
    if ($version -notmatch '^[0-9A-Za-z._+-]+$') {
        Fail "invalid agent version returned by server: $version"
    }

    $tmpBin = Join-Path $workDir 'mangez-agent.exe'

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
        if ($SourceDir -and (Test-Path (Join-Path $SourceDir 'Cargo.toml'))) {
            $cargo = Get-Command cargo -ErrorAction SilentlyContinue
            if ($cargo) {
                Write-Host "Building mangez-agent from local source $SourceDir (fresh, no cache)..."
                $buildTarget = Join-Path $workDir 'cargo-target'
                $env:CARGO_TARGET_DIR = $buildTarget
                try {
                    & cargo build --quiet --release --manifest-path (Join-Path $SourceDir 'Cargo.toml') -p mangez-agent
                    $built = Join-Path $buildTarget 'release\mangez-agent.exe'
                    if ($LASTEXITCODE -eq 0 -and (Test-Path $built)) {
                        Copy-Item -Force $built $tmpBin
                        $downloaded = $true
                    }
                } catch {
                }
            }
        }
        if (-not $downloaded -and (Try-Download "$Server/api/agent/download/mangez-agent-$fullTarget?version=$version" $tmpBin)) {
            Write-Host "Downloaded mangez-agent $version ($fullTarget) from server."
            $downloaded = $true
        } elseif (-not [string]::IsNullOrWhiteSpace($releaseBase)) {
            foreach ($asset in @("mangez-agent-$fullTarget.exe", "mangez-agent-$fullTarget")) {
                if (Try-Download "$($releaseBase.TrimEnd('/'))/v$version/$asset" $tmpBin) {
                    Write-Host "Downloaded mangez-agent $version ($fullTarget) from release."
                    $downloaded = $true
                    break
                }
            }
        }

        if (-not $downloaded) {
            Write-Host "No prebuilt mangez-agent for $fullTarget v$version; building locally with Rust..."
            $cargo = Get-Command cargo -ErrorAction SilentlyContinue
            $git = Get-Command git -ErrorAction SilentlyContinue
            if (-not $cargo -or -not $git) {
                Fail 'no prebuilt agent binary is available and cargo/git were not found. Install Rust (https://rustup.rs) and git, or pass -Binary PATH.'
            }
            $srcDir = Join-Path $workDir 'src'
            $targetDir = Join-Path $workDir 'cargo-target'
            $env:GIT_TERMINAL_PROMPT = '0'
            $cloneOk = $false
            try {
                & git clone --quiet --depth 1 --branch "v$version" $repoUrl $srcDir 2>$null
                if ($LASTEXITCODE -eq 0) { $cloneOk = $true }
            } catch {
            }
            if (-not $cloneOk) {
                Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $srcDir
                & git clone --quiet --depth 1 $repoUrl $srcDir
                if ($LASTEXITCODE -ne 0) {
                    Fail "failed to clone $repoUrl"
                }
            }
            $env:CARGO_TARGET_DIR = $targetDir
            & cargo build --quiet --release --manifest-path (Join-Path $srcDir 'Cargo.toml') -p mangez-agent
            if ($LASTEXITCODE -ne 0) {
                Fail 'local cargo build of mangez-agent failed'
            }
            Copy-Item -Force (Join-Path $targetDir 'release\mangez-agent.exe') $tmpBin
        }
    }

    if ($Mode -eq 'transient' -or $Mode -eq 'transient-root') {
        Write-Host 'Starting transient mangez-agent (no config or files are kept)...'
        $transientArgs = @('transient', '--server', $Server, '--token', $Token)
        if ($Name) { $transientArgs += @('--name', $Name) }
        if ($VncTarget) { $transientArgs += @('--vnc-target', $VncTarget) }
        & $tmpBin @transientArgs
        $transientExit = $LASTEXITCODE
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $workDir
        exit $transientExit
    }

    New-Item -ItemType Directory -Force -Path $configDir | Out-Null

    Write-Host "Enrolling agent with $Server..."
    $enrollArgs = @('enroll', '--server', $Server, '--token', $Token, '--config', $configPath)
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
$RepoUrl = __REPO__
$SourceDir = __SOURCE__

$agentArgs = $args
if ($agentArgs.Count -eq 0) {
    $agentArgs = @('run', '--config', $ConfigPath)
}

$CacheDir = Join-Path ([IO.Path]::GetTempPath()) ('mangez-agent-run-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $CacheDir | Out-Null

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

$version = ''
try {
    $version = (Invoke-WebRequest -UseBasicParsing -Uri "$ServerUrl/api/agent/version/$Target" -TimeoutSec 15).Content.ToString().Trim()
} catch {
}
if ($version -notmatch '^[0-9A-Za-z._+-]+$') {
    $version = ''
}

if ($version) {
    $bin = Join-Path $CacheDir "mangez-agent-$Target-$version.exe"
    if ($SourceDir -and (Test-Path (Join-Path $SourceDir 'Cargo.toml'))) {
        $cargo = Get-Command cargo -ErrorAction SilentlyContinue
        if ($cargo) {
            $buildTarget = Join-Path $CacheDir 'cargo-target'
            $env:CARGO_TARGET_DIR = $buildTarget
            try {
                & cargo build --quiet --release --manifest-path (Join-Path $SourceDir 'Cargo.toml') -p mangez-agent 2>$null
                $built = Join-Path $buildTarget 'release\mangez-agent.exe'
                if ($LASTEXITCODE -eq 0 -and (Test-Path $built)) {
                    Copy-Item -Force $built $bin
                }
            } catch {
            }
        }
    }
    if (-not (Test-Path $bin)) {
        $tmp = Join-Path $CacheDir (".mangez-agent-$Target-$version." + $PID + ".exe")
        $downloaded = $false
        if (Try-Download "$ServerUrl/api/agent/download/mangez-agent-$Target?version=$version" $tmp) {
            $downloaded = $true
        } elseif ($ReleaseBase) {
            foreach ($asset in @("mangez-agent-$Target.exe", "mangez-agent-$Target")) {
                if (Try-Download "$($ReleaseBase.TrimEnd('/'))/v$version/$asset" $tmp) {
                    $downloaded = $true
                    break
                }
            }
        }
        if (-not $downloaded) {
            $cargo = Get-Command cargo -ErrorAction SilentlyContinue
            $git = Get-Command git -ErrorAction SilentlyContinue
            if ($cargo -and $git) {
                $src = Join-Path $CacheDir (".src-$Target-$version-" + $PID)
                Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $src
                $env:GIT_TERMINAL_PROMPT = '0'
                $cloned = $false
                try {
                    & git clone --quiet --depth 1 --branch "v$version" $RepoUrl $src 2>$null
                    if ($LASTEXITCODE -eq 0) { $cloned = $true }
                } catch {
                }
                if (-not $cloned) {
                    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $src
                    try {
                        & git clone --quiet --depth 1 $RepoUrl $src 2>$null
                        if ($LASTEXITCODE -eq 0) { $cloned = $true }
                    } catch {
                    }
                }
                if ($cloned) {
                    $targetDir = Join-Path $src 'target'
                    $env:CARGO_TARGET_DIR = $targetDir
                    try {
                        & cargo build --quiet --release --manifest-path (Join-Path $src 'Cargo.toml') -p mangez-agent 2>$null
                        $built = Join-Path $targetDir 'release\mangez-agent.exe'
                        if ($LASTEXITCODE -eq 0 -and (Test-Path $built)) {
                            Copy-Item -Force $built $tmp
                            $downloaded = $true
                        }
                    } catch {
                    }
                }
                Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $src
                if (-not $downloaded) {
                    Remove-Item -Force -ErrorAction SilentlyContinue $tmp
                }
            }
        }
        if ($downloaded) {
            try {
                Move-Item -Force $tmp $bin
            } catch {
                Remove-Item -Force -ErrorAction SilentlyContinue $tmp
            }
        }
    }
    if (Test-Path $bin) {
        & $bin @agentArgs
        $code = $LASTEXITCODE
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $CacheDir
        exit $code
    }
}

Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $CacheDir
Write-Error "mangez-agent: failed to obtain agent $version for $Target from $ServerUrl"
exit 1
'@

$launcherContent = $launcherTemplate.
    Replace('__SERVER__', (PsQuote $Server)).
    Replace('__TARGET__', (PsQuote $fullTarget)).
    Replace('__CONFIG__', (PsQuote $configPath)).
    Replace('__RELEASE__', (PsQuote $releaseBase)).
    Replace('__REPO__', (PsQuote $repoUrl)).
    Replace('__SOURCE__', (PsQuote $SourceDir))

New-Item -ItemType Directory -Force -Path $binDir | Out-Null
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[IO.File]::WriteAllText($launcherPs1, $launcherContent, $utf8NoBom)

$cmdContent = "@echo off`r`npowershell.exe -NoProfile -ExecutionPolicy Bypass -File `"%~dp0mangez-launcher.ps1`" %*`r`n"
[IO.File]::WriteAllText($launcherCmd, $cmdContent, (New-Object System.Text.ASCIIEncoding))

$taskCommand = "`"$launcherCmd`" run"
if ($Mode -eq 'system') {
    & schtasks.exe /Create /TN 'mangez-agent' /TR $taskCommand /SC ONSTART /RU SYSTEM /RL HIGHEST /F | Out-Null
    if ($LASTEXITCODE -ne 0) { Fail 'failed to create the Windows startup task' }
    & schtasks.exe /Run /TN 'mangez-agent' | Out-Null
    Write-Host 'mangez-agent is installed, enrolled, and running as a Windows startup task (SYSTEM).'
    Write-Host 'Logs: Event Viewer / Task Scheduler (task "mangez-agent")'
} else {
    & schtasks.exe /Create /TN 'mangez-agent' /TR $taskCommand /SC ONLOGON /F | Out-Null
    if ($LASTEXITCODE -ne 0) { Fail 'failed to create the Windows logon task' }
    & schtasks.exe /Run /TN 'mangez-agent' | Out-Null
    Write-Host 'mangez-agent is installed, enrolled, and running as a Windows logon task.'
}
