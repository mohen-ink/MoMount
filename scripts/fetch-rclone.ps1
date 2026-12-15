param(
    [switch]$Force
)

$ErrorActionPreference = "Stop"

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
$BinariesDir = Join-Path $RepoRoot "src-tauri\binaries"
$TargetExe = Join-Path $BinariesDir "rclone-x86_64-pc-windows-msvc.exe"
$DownloadUrl = "https://downloads.rclone.org/v1.76.1/rclone-v1.76.1-windows-amd64.zip"

if ((Test-Path -LiteralPath $TargetExe) -and -not $Force) {
    $item = Get-Item -LiteralPath $TargetExe
    if ($item.Length -gt 0) {
        Write-Host "rclone binary already exists at $TargetExe ($($item.Length) bytes). Use -Force to re-download."
        exit 0
    }
}

if (-not (Test-Path -LiteralPath $BinariesDir)) {
    New-Item -ItemType Directory -Path $BinariesDir -Force | Out-Null
}

$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("momount-rclone-" + [System.Guid]::NewGuid().ToString("N"))
$ZipPath = Join-Path $TempDir "rclone-v1.76.1-windows-amd64.zip"
$ExtractDir = Join-Path $TempDir "extracted"

try {
    New-Item -ItemType Directory -Path $TempDir -Force | Out-Null
    New-Item -ItemType Directory -Path $ExtractDir -Force | Out-Null

    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $prevProgress = $ProgressPreference
    $ProgressPreference = "SilentlyContinue"

    Write-Host "Downloading rclone from $DownloadUrl ..."
    Invoke-WebRequest -Uri $DownloadUrl -OutFile $ZipPath -UseBasicParsing

    $ProgressPreference = $prevProgress

    $hash = (Get-FileHash -LiteralPath $ZipPath -Algorithm SHA256).Hash
    if ($hash -ne "dd427474e0cdb8bf1461c742340c893f153ec7bede92e5c1c80659248ec1dfa8") {
        throw "rclone archive SHA-256 mismatch: $hash"
    }

    Write-Host "Extracting archive ..."
    Expand-Archive -LiteralPath $ZipPath -DestinationPath $ExtractDir -Force

    $RcloneExe = Get-ChildItem -Path $ExtractDir -Filter "rclone.exe" -Recurse -File | Select-Object -First 1
    if ($null -eq $RcloneExe) {
        throw "rclone.exe was not found inside the downloaded archive."
    }

    Copy-Item -LiteralPath $RcloneExe.FullName -Destination $TargetExe -Force
    Write-Host "Installed rclone to $TargetExe"

    & $TargetExe version | Select-Object -First 3
}
finally {
    if (Test-Path -LiteralPath $TempDir) {
        Remove-Item -LiteralPath $TempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
