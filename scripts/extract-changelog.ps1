param(
    [Parameter(Mandatory = $true)]
    [string]$Tag,

    [string]$ChangelogPath = "CHANGELOG.md",

    [string]$OutFile = ""
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path -LiteralPath $ChangelogPath)) {
    throw "Changelog file not found: $ChangelogPath"
}

$version = $Tag.Trim() -replace '^[vV]', ''
$escapedVersion = [regex]::Escape($version)
$lines = Get-Content -LiteralPath $ChangelogPath -Encoding UTF8

function Extract-Section {
    param(
        [string[]]$AllLines,
        [string]$HeaderRegex
    )

    $capturing = $false
    $captured = New-Object System.Collections.Generic.List[string]

    foreach ($line in $AllLines) {
        if (-not $capturing) {
            if ($line -match $HeaderRegex) {
                $capturing = $true
            }
            continue
        }

        # Stop at the next level-2 heading or markdown link reference footer
        if ($line -match '^##\s+' -or $line -match '^\[[^\]]+\]:\s+https?://') {
            break
        }

        $captured.Add($line)
    }

    return ($captured -join "`n").Trim()
}

# Match headings like: ## [0.1.0] - 2026-12-04, ## [v0.1.0], ## 0.1.0
$versionPattern = "^##\s+\[?[vV]?$escapedVersion\]?(\s|$|[-–—])"
$notes = Extract-Section -AllLines $lines -HeaderRegex $versionPattern

if ([string]::IsNullOrWhiteSpace($notes)) {
    Write-Warning "No matching section for version '$version' found in $ChangelogPath; trying [Unreleased] section."
    $notes = Extract-Section -AllLines $lines -HeaderRegex "^##\s+\[?Unreleased\]?(\s|$)"
}

if ([string]::IsNullOrWhiteSpace($notes)) {
    Write-Warning "No changelog content found for '$Tag'; using fallback release note."
    $notes = "MoMount $Tag release."
}

if (-not [string]::IsNullOrWhiteSpace($OutFile)) {
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($OutFile, $notes + "`n", $utf8NoBom)
    Write-Host "Extracted release notes for $Tag to $OutFile ($($notes.Length) chars)."
}
else {
    Write-Output $notes
}
