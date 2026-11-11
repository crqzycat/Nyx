# Writes latest.json for the updater after a release build.
# Usage (from the repo root):  .\tools\make-latest.ps1 -Version 1.0.1 -Notes "What is new"
# Then upload latest.json to the root of nyx-launcher.at and the installer to /download/.
param(
  [Parameter(Mandatory = $true)][string]$Version,
  [string]$Notes = "",
  [string]$Bundle = (Join-Path $PSScriptRoot "..\target\release\bundle\nsis"),
  [string]$Out = (Join-Path (Get-Location) "latest.json")
)

$exe = "Nyx_${Version}_x64-setup.exe"
$sigFile = Join-Path $Bundle "$exe.sig"
if (-not (Test-Path $sigFile)) {
  throw "Missing $sigFile. Build with TAURI_SIGNING_PRIVATE_KEY set and createUpdaterArtifacts enabled."
}

$manifest = [ordered]@{
  version  = $Version
  notes    = $Notes
  pub_date = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
  platforms = [ordered]@{
    "windows-x86_64" = [ordered]@{
      signature = (Get-Content $sigFile -Raw).Trim()
      url       = "https://nyx-launcher.at/download/$exe"
    }
  }
}

$json = $manifest | ConvertTo-Json -Depth 5
[System.IO.File]::WriteAllText($Out, $json, (New-Object System.Text.UTF8Encoding $false))
Write-Host "Wrote $Out for version $Version. Upload it together with $exe."
