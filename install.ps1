# S3A One-Line Installer for Windows PowerShell
$ErrorActionPreference = 'Stop'

$Repo = "ashleycribb/s3a-storage"
$InstallDir = Join-Path $env:USERPROFILE ".s3a\bin"

Write-Host "=================================================" -ForegroundColor Cyan
Write-Host "   Stratified Simplicial Storage Architecture   " -ForegroundColor Cyan
Write-Host "                 S3A Installer                  " -ForegroundColor Cyan
Write-Host "=================================================" -ForegroundColor Cyan

# Chosen before any download, so a failed release fetch cannot be hidden by a source build.
if ($env:S3A_INSTALL_FROM_SOURCE -eq "1") {
    Write-Host "S3A_INSTALL_FROM_SOURCE=1: installing with 'cargo install s3a-cli' and not downloading a release."
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        Write-Error "cargo is not installed." -ErrorAction Continue
        exit 1
    }
    cargo install s3a-cli
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    exit 0
}

$Arch = $env:PROCESSOR_ARCHITECTURE
switch ($Arch) {
    "AMD64" { $Target = "x86_64-pc-windows-msvc" }
    "ARM64" {
        Write-Error "No prebuilt S3A binary for Windows ARM64. Refusing to install the x64 zip. Source install is separate: set S3A_INSTALL_FROM_SOURCE=1 before running this installer." -ErrorAction Continue
        exit 1
    }
    default {
        Write-Error "Unsupported Windows architecture: $Arch" -ErrorAction Continue
        exit 1
    }
}

$ArchiveName = "s3a-$Target.zip"
$ChecksumName = "$ArchiveName.sha256"

$ApiUrl = "https://api.github.com/repos/$Repo/releases/latest"
try {
    $ReleaseInfo = Invoke-RestMethod -Uri $ApiUrl -Headers @{ "User-Agent" = "S3A-Installer" }
    $LatestTag = $ReleaseInfo.tag_name
} catch {
    Write-Error "Failed to read the latest release tag from ${ApiUrl}: $($_.Exception.Message)" -ErrorAction Continue
    exit 1
}
if ([string]::IsNullOrWhiteSpace([string]$LatestTag)) {
    Write-Error "GitHub API response from ${ApiUrl} did not include a release tag." -ErrorAction Continue
    exit 1
}

$BaseUrl = "https://github.com/$Repo/releases/download/$LatestTag"
$DownloadUrl = "$BaseUrl/$ArchiveName"
$ChecksumUrl = "$BaseUrl/$ChecksumName"

$TempDir = Join-Path $env:TEMP ([Guid]::NewGuid().ToString())
New-Item -ItemType Directory -Path $TempDir -Force | Out-Null

try {
    $ZipPath = Join-Path $TempDir $ArchiveName
    Write-Host "Downloading S3A ($LatestTag for $Target)..." -ForegroundColor Green
    try {
        Invoke-WebRequest -Uri $DownloadUrl -OutFile $ZipPath -UseBasicParsing
    } catch {
        Write-Error "Failed to download ${DownloadUrl}: $($_.Exception.Message)" -ErrorAction Continue
        exit 1
    }

    try {
        $ExpectedChecksumRaw = (Invoke-WebRequest -Uri $ChecksumUrl -UseBasicParsing).Content.Trim()
    } catch {
        Write-Error "Checksum file missing or failed to download ${ChecksumUrl}: $($_.Exception.Message)" -ErrorAction Continue
        exit 1
    }
    $ExpectedHash = (($ExpectedChecksumRaw -split '\s+')[0]).ToLower()
    if ([string]::IsNullOrWhiteSpace($ExpectedHash)) {
        Write-Error "Checksum file at ${ChecksumUrl} did not contain a SHA-256 hash." -ErrorAction Continue
        exit 1
    }
    $ActualHash = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLower()
    if ($ActualHash -ne $ExpectedHash) {
        Write-Error "Checksum verification failed for ${DownloadUrl}. Expected: $ExpectedHash, Got: $ActualHash" -ErrorAction Continue
        exit 1
    }
    Write-Host "Checksum verification passed." -ForegroundColor Green

    if (-not (Test-Path $InstallDir)) {
        New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    }

    Write-Host "Extracting binaries to $InstallDir..." -ForegroundColor Green
    Expand-Archive -Path $ZipPath -DestinationPath $TempDir -Force

    $copied = @()
    foreach ($exe in @(Get-ChildItem -Path $TempDir -Recurse -Filter "s3a*.exe" -File)) {
        $dest = Join-Path $InstallDir $exe.Name
        Copy-Item -LiteralPath $exe.FullName -Destination $dest -Force
        if (Test-Path -LiteralPath $dest) {
            $copied += $dest
        }
    }
    if ($copied.Count -eq 0) {
        Write-Error "Error: failed to extract s3a from ${ArchiveName}" -ErrorAction Continue
        exit 1
    }

    # Add to User PATH if not already present
    $UserPath = [Environment]::GetEnvironmentVariable("Path", [EnvironmentVariableTarget]::User)
    if ($UserPath -notlike "*$InstallDir*") {
        Write-Host "Adding $InstallDir to User PATH..." -ForegroundColor Cyan
        [Environment]::SetEnvironmentVariable("Path", "$UserPath;$InstallDir", [EnvironmentVariableTarget]::User)
        $env:Path += ";$InstallDir"
    }

    $ExePath = Join-Path $InstallDir "s3a.exe"
    if (-not (Test-Path -LiteralPath $ExePath)) {
        Write-Error "Error: ${ExePath} did not run" -ErrorAction Continue
        exit 1
    }
    & $ExePath help
    if ($LASTEXITCODE -ne 0) {
        Write-Error "Error: ${ExePath} did not run" -ErrorAction Continue
        exit 1
    }

    Write-Host ""
    Write-Host "=================================================" -ForegroundColor Green
    Write-Host "S3A installed successfully!" -ForegroundColor Green
    Write-Host ""
    Write-Host "Next steps:" -ForegroundColor Cyan
    Write-Host "  1. Initialize your first vault:"
    Write-Host "     s3a init"
    Write-Host "  2. Run the interactive tour:"
    Write-Host "     s3a tour"
    Write-Host "  3. See available commands:"
    Write-Host "     s3a help"
    Write-Host "=================================================" -ForegroundColor Green
} finally {
    Remove-Item -Path $TempDir -Recurse -Force -ErrorAction SilentlyContinue
}
