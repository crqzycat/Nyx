# Writes latest.json for the updater after a release build.
# Usage (from the repo root):  .\tools\make-latest.ps1 -Version 1.0.1 -Notes "What is new"
# Then upload latest.json to the root of nyx-launcher.at and the installers to /download/.
# Linux is added when the AppImage and its .sig are in -LinuxBundle (build them on Linux, copy them here).
param(
  [Parameter(Mandatory = $true)][string]$Version,
  [string]$Notes = "",
  [string]$Bundle = "",
  [string]$LinuxBundle = "",
  [string]$Out = ""
)

# $PSScriptRoot can be empty inside param defaults, so the paths are resolved here instead.
$scriptDir = $PSScriptRoot
if (-not $scriptDir) { $scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path }
if (-not $scriptDir) { $scriptDir = Join-Path (Get-Location).Path "tools" }
$repoRoot = Split-Path -Parent $scriptDir

if (-not $Bundle)      { $Bundle      = Join-Path $repoRoot "target\release\bundle\nsis" }
if (-not $LinuxBundle) { $LinuxBundle = Join-Path $repoRoot "target\release\bundle\appimage" }
if (-not $Out)         { $Out         = Join-Path (Get-Location).Path "latest.json" }

$exe = "Nyx_${Version}_x64-setup.exe"
$sigFile = Join-Path $Bundle "$exe.sig"
if (-not (Test-Path $sigFile)) {
  throw "Missing $sigFile. Build with TAURI_SIGNING_PRIVATE_KEY set and createUpdaterArtifacts enabled."
}

$platforms = [ordered]@{
  "windows-x86_64" = [ordered]@{
    signature = (Get-Content $sigFile -Raw).Trim()
    url       = "https://nyx-launcher.at/download/$exe"
  }
}

$appImage = "Nyx_${Version}_amd64.AppImage"
$appImagePath = Join-Path $LinuxBundle $appImage
$linuxSig = Join-Path $LinuxBundle "$appImage.sig"
$withLinux = (Test-Path $linuxSig) -and (Test-Path $appImagePath)
if ($withLinux) {
  $platforms["linux-x86_64"] = [ordered]@{
    signature = (Get-Content $linuxSig -Raw).Trim()
    url       = "https://nyx-launcher.at/download/$appImage"
  }
} else {
  Write-Warning "No AppImage + .sig in $LinuxBundle, latest.json will only contain Windows."
}

$manifest = [ordered]@{
  version   = $Version
  notes     = $Notes
  pub_date  = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
  platforms = $platforms
}

$json = $manifest | ConvertTo-Json -Depth 5
[System.IO.File]::WriteAllText($Out, $json, (New-Object System.Text.UTF8Encoding $false))
Write-Host "Wrote $Out for version $Version. Upload it together with $exe."
if ($withLinux) {
  $hash = (Get-FileHash $appImagePath -Algorithm SHA256).Hash
  Write-Host "Also upload $appImage. SHA-256: $hash"
}