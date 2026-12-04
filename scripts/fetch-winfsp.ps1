param(
    [switch]$Force
)

$ErrorActionPreference = "Stop"

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
$ResourcesDir = Join-Path $RepoRoot "src-tauri\resources"
$TargetMsi = Join-Path $ResourcesDir "winfsp.msi"
$ApiUrl = "https://api.github.com/repos/winfsp/winfsp/releases/latest"
$FallbackUrl = "https://github.com/winfsp/winfsp/releases/download/v2.0/winfsp-2.0.23075.msi"
$MinExpectedBytes = 1048576

if ((Test-Path -LiteralPath $TargetMsi) -and -not $Force) {
    $item = Get-Item -LiteralPath $TargetMsi
    if ($item.Length -gt $MinExpectedBytes) {
        Write-Host "winfsp.msi already exists at $TargetMsi ($($item.Length) bytes). Use -Force to re-download."
        exit 0
    }
}

if (-not (Test-Path -LiteralPath $ResourcesDir)) {
    New-Item -ItemType Directory -Path $ResourcesDir -Force | Out-Null
}

[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$DownloadUrl = $null
try {
    Write-Host "Querying latest WinFsp release from GitHub API ..."
    $headers = @{
        "User-Agent" = "MoMount-Build"
        "Accept"     = "application/vnd.github+json"
    }
    $release = Invoke-RestMethod -Uri $ApiUrl -Headers $headers -TimeoutSec 20
    if ($null -ne $release -and $null -ne $release.assets) {
        $msiAsset = $release.assets | Where-Object { $_.name -match '^winfsp-.*\.msi$' } | Select-Object -First 1
        if ($null -eq $msiAsset) {
            $msiAsset = $release.assets | Where-Object { $_.name -like '*.msi' } | Select-Object -First 1
        }
        if ($null -ne $msiAsset -and $msiAsset.browser_download_url) {
            $DownloadUrl = [string]$msiAsset.browser_download_url
            Write-Host "Resolved WinFsp asset: $($msiAsset.name) ($DownloadUrl)"
        }
    }
}
catch {
    Write-Warning "GitHub API lookup failed ($($_.Exception.Message)); falling back to $FallbackUrl"
}

if ([string]::IsNullOrWhiteSpace($DownloadUrl)) {
    $DownloadUrl = $FallbackUrl
}

$TempMsi = "$TargetMsi.tmp"
$prevProgress = $ProgressPreference
try {
    $ProgressPreference = "SilentlyContinue"
    Write-Host "Downloading WinFsp MSI from $DownloadUrl ..."
    try {
        Invoke-WebRequest -Uri $DownloadUrl -OutFile $TempMsi -UseBasicParsing -TimeoutSec 120
    }
    catch {
        if ($DownloadUrl -ne $FallbackUrl) {
            Write-Warning "Primary download failed ($($_.Exception.Message)); retrying fallback URL $FallbackUrl ..."
            Invoke-WebRequest -Uri $FallbackUrl -OutFile $TempMsi -UseBasicParsing -TimeoutSec 120
        }
        else {
            throw
        }
    }

    $downloaded = Get-Item -LiteralPath $TempMsi
    if ($downloaded.Length -le $MinExpectedBytes) {
        throw "Downloaded WinFsp MSI is unexpectedly small ($($downloaded.Length) bytes)."
    }

    # Verify OLE Compound Document / MSI signature (D0 CF 11 E0)
    $headerBytes = New-Object byte[] 4
    $fs = [System.IO.File]::OpenRead($TempMsi)
    try {
        $readCount = $fs.Read($headerBytes, 0, 4)
    }
    finally {
        $fs.Dispose()
    }
    if ($readCount -lt 4 -or $headerBytes[0] -ne 0xD0 -or $headerBytes[1] -ne 0xCF -or $headerBytes[2] -ne 0x11 -or $headerBytes[3] -ne 0xE0) {
        throw "Downloaded file does not have a valid MSI header."
    }

    Move-Item -LiteralPath $TempMsi -Destination $TargetMsi -Force
    $finalItem = Get-Item -LiteralPath $TargetMsi
    Write-Host "Installed winfsp.msi to $TargetMsi ($($finalItem.Length) bytes)"
}
finally {
    $ProgressPreference = $prevProgress
    if (Test-Path -LiteralPath $TempMsi) {
        Remove-Item -LiteralPath $TempMsi -Force -ErrorAction SilentlyContinue
    }
}
