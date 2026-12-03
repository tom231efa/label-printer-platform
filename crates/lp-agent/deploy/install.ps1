[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Server,

    [Parameter(Mandatory = $true)]
    [string]$Code,

    [Parameter(Mandatory = $false)]
    [string]$CaCert,

    [Parameter(Mandatory = $false)]
    [switch]$AllowInsecureLan,

    [Parameter(Mandatory = $false)]
    [switch]$SelectAll,

    [Parameter(Mandatory = $false)]
    [string]$Select,

    # Supports bare device keys or <transport>:<device_key> (usb:, bt_classic:, ble:, wifi_direct:).
    [Parameter(Mandatory = $false)]
    [string]$Deselect,

    [Parameter(Mandatory = $false)]
    [switch]$ReplaceSelection,

    [Parameter(Mandatory = $false)]
    [string]$AddWifiSsid,

    [Parameter(Mandatory = $false)]
    [string]$AddWifiModel,

    [Parameter(Mandatory = $false)]
    [switch]$StopService
)

# Pure ASCII script (no BOM) so Windows PowerShell 5.1 Invoke-RestMethod (irm) parses it
# reliably regardless of HTTP Content-Type charset or local ANSI code page.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$serverBase = $Server.Trim().TrimEnd('/')
$pairCode = $Code.Trim()
if ([string]::IsNullOrWhiteSpace($serverBase)) {
    Write-Error 'Server address is required.'
    exit 2
}
if ([string]::IsNullOrWhiteSpace($pairCode)) {
    Write-Error 'Pair code is required.'
    exit 2
}
if ($SelectAll.IsPresent -and -not [string]::IsNullOrWhiteSpace($Select)) {
    Write-Error '-SelectAll and -Select cannot be used together.'
    exit 2
}
if ($ReplaceSelection.IsPresent -and -not $SelectAll.IsPresent -and [string]::IsNullOrWhiteSpace($Select) -and [string]::IsNullOrWhiteSpace($AddWifiSsid)) {
    Write-Error '-ReplaceSelection requires -SelectAll, -Select, or -AddWifiSsid.'
    exit 2
}
if (-not [string]::IsNullOrWhiteSpace($AddWifiModel) -and [string]::IsNullOrWhiteSpace($AddWifiSsid)) {
    Write-Error '-AddWifiModel requires -AddWifiSsid.'
    exit 2
}

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = New-Object Security.Principal.WindowsPrincipal($identity)
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Error 'Administrator privileges are required. Please run PowerShell as Administrator.'
    exit 1
}

$arch = $env:PROCESSOR_ARCHITECTURE
$archWow64 = $env:PROCESSOR_ARCHITEW6432
$isX64 = [Environment]::Is64BitOperatingSystem -and (($arch -eq 'AMD64') -or ($archWow64 -eq 'AMD64'))
if (-not $isX64) {
    Write-Error 'Only 64-bit Windows (x86_64) is supported.'
    exit 1
}

try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
} catch {
    # Newer runtimes manage TLS protocols at the OS level.
}

$binName = 'lp-agent-windows-x86_64.exe'
$tmpDir = Join-Path ([IO.Path]::GetTempPath()) ('lp-agent-install-' + [Guid]::NewGuid().ToString('N'))
$prevPairCode = $env:LP_AGENT_PAIR_CODE
$hadPrevPairCode = Test-Path Env:LP_AGENT_PAIR_CODE

try {
    New-Item -ItemType Directory -Path $tmpDir -Force | Out-Null
    $binPath = Join-Path $tmpDir $binName
    $sumsPath = Join-Path $tmpDir 'SHA256SUMS'

    Write-Host 'Downloading lp-agent...'
    Invoke-WebRequest -UseBasicParsing -Uri ($serverBase + '/agent/download/' + $binName) -OutFile $binPath
    Invoke-WebRequest -UseBasicParsing -Uri ($serverBase + '/agent/download/SHA256SUMS') -OutFile $sumsPath

    $expectedHash = $null
    foreach ($line in (Get-Content -LiteralPath $sumsPath)) {
        if ([string]::IsNullOrWhiteSpace($line)) {
            continue
        }
        $trimmed = $line.Trim()
        if ($trimmed -match '^([0-9a-fA-F]{64})\s+\*?(.+)$') {
            if ($Matches[2].Trim() -eq $binName) {
                $expectedHash = $Matches[1].ToLowerInvariant()
                break
            }
        }
    }
    if ([string]::IsNullOrEmpty($expectedHash)) {
        throw 'SHA256SUMS does not contain an entry for lp-agent-windows-x86_64.exe.'
    }

    $actualHash = (Get-FileHash -LiteralPath $binPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actualHash -ne $expectedHash) {
        throw 'SHA-256 checksum verification failed.'
    }

    $installArgs = @('setup', '--server', $serverBase)
    if (-not [string]::IsNullOrWhiteSpace($CaCert)) {
        $installArgs += @('--ca-cert', $CaCert)
    }
    if ($AllowInsecureLan.IsPresent) {
        $installArgs += '--allow-insecure-lan'
    }
    if ($SelectAll.IsPresent) {
        $installArgs += '--select-all'
    } elseif (-not [string]::IsNullOrWhiteSpace($Select)) {
        $installArgs += @('--select', $Select)
    }
    if (-not [string]::IsNullOrWhiteSpace($Deselect)) {
        $installArgs += @('--deselect', $Deselect)
    }
    if ($ReplaceSelection.IsPresent) {
        $installArgs += '--replace-selection'
    }
    if (-not [string]::IsNullOrWhiteSpace($AddWifiSsid)) {
        $installArgs += @('--add-wifi-ssid', $AddWifiSsid)
    }
    if (-not [string]::IsNullOrWhiteSpace($AddWifiModel)) {
        $installArgs += @('--add-wifi-model', $AddWifiModel)
    }
    if ($StopService.IsPresent) {
        $installArgs += '--stop-service'
    }

    # Pass pair code via environment variable so it is never echoed or exposed in child argv.
    $env:LP_AGENT_PAIR_CODE = $pairCode
    # The program writes UTF-8. Without this, captured or redirected output is decoded with the
    # console code page and non-ASCII text comes out garbled.
    $prevOutputEncoding = $null
    try {
        $prevOutputEncoding = [Console]::OutputEncoding
        [Console]::OutputEncoding = [Text.Encoding]::UTF8
    } catch {
        $prevOutputEncoding = $null
    }
    try {
        & $binPath @installArgs
        $exitCode = $LASTEXITCODE
    } finally {
        if ($null -ne $prevOutputEncoding) {
            try { [Console]::OutputEncoding = $prevOutputEncoding } catch { }
        }
    }
    if ($exitCode -ne 0) {
        exit $exitCode
    }
} finally {
    if ($hadPrevPairCode) {
        $env:LP_AGENT_PAIR_CODE = $prevPairCode
    } else {
        Remove-Item Env:LP_AGENT_PAIR_CODE -ErrorAction SilentlyContinue
    }
    if (Test-Path -LiteralPath $tmpDir) {
        Remove-Item -LiteralPath $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
