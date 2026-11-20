# Builds the packaged sidecar: ml-sidecar\dist\cue-sidecar\cue-sidecar.exe (PyInstaller --onedir) and reports size + cold start.
# Run from anywhere:  powershell -NoProfile -ExecutionPolicy Bypass -File ml-sidecar\build.ps1
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
  & .\.venv\Scripts\python.exe -m PyInstaller --noconfirm --onedir --console --name cue-sidecar --contents-directory _lib --collect-all moonshine_voice --collect-all pyaudiowpatch --collect-data certifi entry.py
  if ($LASTEXITCODE) { throw 'PyInstaller failed' }
  $dir = Join-Path $PSScriptRoot 'dist\cue-sidecar'
  $mb = [math]::Round((Get-ChildItem $dir -Recurse | Measure-Object Length -Sum).Sum / 1MB, 1)
  # cold start: time from launch until the port line appears
  $token = -join (1..32 | ForEach-Object { '{0:x}' -f (Get-Random -Max 16) })
  $psi = [Diagnostics.ProcessStartInfo]::new("$dir\cue-sidecar.exe")
  $psi.RedirectStandardInput = $true; $psi.RedirectStandardOutput = $true; $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true
  $sw = [Diagnostics.Stopwatch]::StartNew()
  $p = [Diagnostics.Process]::Start($psi)
  $p.StandardInput.WriteLine($token); $p.StandardInput.Flush()
  $line = $p.StandardOutput.ReadLine()
  $ms = $sw.ElapsedMilliseconds
  $p.StandardInput.Close(); $exited = $p.WaitForExit(5000); if (-not $exited) { $p.Kill() }
  Write-Host "built $dir  size=${mb}MB  cold-start-to-port=${ms}ms  port-line=$line  exits-on-stdin-close=$exited"
} finally { Pop-Location }
