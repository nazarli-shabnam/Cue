# Builds the packaged sidecar: ml-sidecar\dist\cue-sidecar\cue-sidecar.exe (PyInstaller --onedir) and reports size + cold start.
# The grounding code is the repo's `eval` package (--paths ..); rapidocr ships its own OCR models. The detector, CLIP and ranker
# weights come from the repo's models\ folder (see CLAUDE.md for how to fetch them) and are staged next to the exe in models\;
# only the files the runtime reads are copied (not the 336 MB fp32 CLIP vision model).
# Run from anywhere:  powershell -NoProfile -ExecutionPolicy Bypass -File ml-sidecar\build.ps1
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
  & .\.venv\Scripts\python.exe -m PyInstaller --noconfirm --onedir --console --name cue-sidecar --contents-directory _lib --collect-all moonshine_voice --collect-all pyaudiowpatch --collect-all rapidocr_onnxruntime --collect-data certifi --paths .. --hidden-import eval.methods.hybrid entry.py
  if ($LASTEXITCODE) { throw 'PyInstaller failed' }
  $dir = Join-Path $PSScriptRoot 'dist\cue-sidecar'
  # OpenCV (pulled in by rapidocr) ships an FFmpeg video library under the LGPL. Cue never reads video, so leave it out.
  Get-ChildItem $dir -Recurse -Filter 'opencv_videoio_ffmpeg*.dll' | Remove-Item -Force
  $models = Join-Path $PSScriptRoot '..\models'
  $stage = Join-Path $dir 'models'
  Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
  $weights = @('icon-detect-v3\icon_detect_v3.onnx', 'icon-detect-v3\LICENSE', 'clip-vit-b32\tokenizer.json', 'clip-vit-b32\onnx\text_model_int8.onnx',
               'clip-vit-b32\onnx\vision_model_int8.onnx', 'icon-ranker\ranker.npz')
  foreach ($w in $weights) {
    $from = Join-Path $models $w
    if (-not (Test-Path $from)) { throw "missing model file models\${w}: run  python -m eval.fetch_models  from the repo root first" }
    $to = Join-Path $stage $w
    New-Item -ItemType Directory -Force (Split-Path $to) | Out-Null
    Copy-Item $from $to
  }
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
