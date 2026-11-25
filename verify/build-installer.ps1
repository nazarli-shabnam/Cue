# Builds the Windows installer: the PyInstaller sidecar (with the grounding models staged in it), then the Tauri NSIS bundle.
#   powershell -NoProfile -ExecutionPolicy Bypass -File verify\build-installer.ps1 [-SkipSidecar]
# Needs: pnpm install, the sidecar venv (ml-sidecar\.venv), and the models (python -m eval.fetch_models). Heavy (PyInstaller, a Rust
# release build and NSIS compression of ~700 MB): close other big apps first. NSIS is downloaded by Tauri on first use.
param([switch]$SkipSidecar)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
try {
  if (-not $SkipSidecar) {
    & powershell -NoProfile -ExecutionPolicy Bypass -File ml-sidecar\build.ps1
    if ($LASTEXITCODE) { throw 'sidecar build failed' }
  }
  if (-not (Test-Path ml-sidecar\dist\cue-sidecar\cue-sidecar.exe)) { throw 'ml-sidecar\dist\cue-sidecar is missing: run without -SkipSidecar' }
  if (-not (Test-Path ml-sidecar\dist\cue-sidecar\models)) { throw 'the sidecar bundle has no models folder: run python -m eval.fetch_models, then rebuild' }
  & pnpm tauri build
  if ($LASTEXITCODE) { throw 'tauri build failed' }
  $setup = Get-ChildItem src-tauri\target\release\bundle\nsis -Filter *-setup.exe | Sort-Object LastWriteTime -Descending | Select-Object -First 1
  if (-not $setup) { throw 'no installer was produced' }
  $hash = (Get-FileHash $setup.FullName -Algorithm SHA256).Hash.ToLower()
  Write-Host ("installer {0}  size={1:N0} MB  sha256={2}" -f $setup.FullName, ($setup.Length / 1MB), $hash)
} finally { Pop-Location }
