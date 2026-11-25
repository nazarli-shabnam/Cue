# M8c live check: Rust captures Notepad, the sidecar's `ground` handler finds the File menu, and the box lands on the UIA element.
#   powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\run-m8c-checks.ps1
# Needs the embedded debug build:  pnpm exec vite build; cd src-tauri; cargo build --features tauri/custom-protocol
# and the grounding models under models\ (see CLAUDE.md). Opens its own Notepad window (and closes only that one), starts cue with
# CUE_GROUND_PROBE and reads the result from its log. Heavy (OCR + detector + CLIP): close other big apps first.
param([string]$Exe = "$PSScriptRoot\..\src-tauri\target\debug\cue.exe", [string]$OutDir = "$env:TEMP\cue-m8c", [int]$MaxWarmMs = 8000, [switch]$Packaged)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null
$Exe = (Resolve-Path $Exe).Path
$log = Join-Path $OutDir 'cue.log'
$results = @()
function Check($name, $ok, $detail = '') { $script:results += [pscustomobject]@{ Name = $name; Ok = [bool]$ok; Detail = $detail }; Write-Host ("{0,-4} {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail) }

Get-Process cue -ErrorAction SilentlyContinue | ForEach-Object { try { $_.Kill(); $_.WaitForExit(3000) } catch {} }
# -Packaged: run against the PyInstaller bundle from ml-sidecar\build.ps1 (with its own models\ folder), not the dev venv + repo models.
$bundle = Join-Path (Split-Path $Exe) 'cue-sidecar'
if ($Packaged) {
  $src = Join-Path $PSScriptRoot '..\ml-sidecar\dist\cue-sidecar'
  if (-not (Test-Path $src)) { throw 'run ml-sidecar\build.ps1 first' }
  Remove-Item -Recurse -Force $bundle -ErrorAction SilentlyContinue
  Copy-Item -Recurse -Force $src $bundle
} elseif (Test-Path $bundle) { Remove-Item -Recurse -Force $bundle }  # a stale bundle would shadow the venv
if (Get-Process notepad -ErrorAction SilentlyContinue) { throw 'Notepad is already running. Close it (and save your work) first; this check opens and closes its own window.' }
$t0 = Get-Date
$np = Start-Process notepad.exe -PassThru
Start-Sleep -Seconds 3
$cfg = Join-Path $OutDir 'config'; Remove-Item -Recurse -Force $cfg -ErrorAction SilentlyContinue
$cue = $null
$rx = 'ground probe: (cold|warm) total_ms=(\d+) sidecar_ms=(\d+) stage=(\S+) rect=(none|\[-?\d+,-?\d+,\d+,\d+\]) uia=(none|\[-?\d+,-?\d+,\d+,\d+\])'
try {
  Remove-Item $log -ErrorAction SilentlyContinue
  $env:CUE_GROUND_PROBE = 'notepad.exe|Click the File menu'; $env:CUE_CONFIG_DIR = $cfg
  $cue = Start-Process -FilePath $Exe -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $OutDir 'out.log') -WindowStyle Hidden
  Remove-Item Env:CUE_GROUND_PROBE, Env:CUE_CONFIG_DIR
  $end = (Get-Date).AddSeconds(240)
  $passes = @()
  while ((Get-Date) -lt $end) {
    $t = [string](Get-Content -Raw $log -ErrorAction SilentlyContinue)
    $passes = @([regex]::Matches($t, $rx))
    if ($passes.Count -ge 2 -or $t -match 'ground probe: (no window|error)') { break }
    Start-Sleep -Milliseconds 500
  }
  $err = if ($t -match 'ground probe: (no window|error[^\r\n]*)') { $Matches[1] } else { '' }
  Check 'cold and warm probes finished' ($passes.Count -ge 2) $err
  if ($passes.Count -ge 2) {
    $warm = $passes[1].Groups
    Check 'a box was found' ($warm[5].Value -ne 'none') "stage=$($warm[4].Value)"
    Check 'UIA reference available' ($warm[6].Value -ne 'none') $warm[6].Value
    if ($warm[5].Value -ne 'none' -and $warm[6].Value -ne 'none') {
      $g = [regex]::Match($warm[5].Value, '\[(-?\d+),(-?\d+),(\d+),(\d+)\]').Groups; $u = [regex]::Match($warm[6].Value, '\[(-?\d+),(-?\d+),(\d+),(\d+)\]').Groups
      $cx = [int]$g[1].Value + [int]$g[3].Value / 2; $cy = [int]$g[2].Value + [int]$g[4].Value / 2
      $inside = $cx -ge [int]$u[1].Value -and $cx -lt [int]$u[1].Value + [int]$u[3].Value -and $cy -ge [int]$u[2].Value -and $cy -lt [int]$u[2].Value + [int]$u[4].Value
      Check 'box centre is inside the UIA File element' $inside "ground $($warm[5].Value) uia $($warm[6].Value)"
    }
    Check "warm call under $MaxWarmMs ms" ([int]$warm[2].Value -lt $MaxWarmMs) "warm $($warm[2].Value) ms (sidecar $($warm[3].Value) ms), cold $($passes[0].Groups[2].Value) ms (debug build)"
    $rss = (Get-Process -Name python,cue-sidecar -ErrorAction SilentlyContinue | Measure-Object WorkingSet64 -Sum).Sum / 1MB
    Write-Host ("info sidecar python working set about {0:N0} MB" -f $rss)
  }
} finally {
  if ($cue) { try { $cue.Kill(); $cue.WaitForExit(3000) } catch {} }
  Get-Process notepad -ErrorAction SilentlyContinue | Where-Object { $_.StartTime -gt $t0 } | ForEach-Object { try { $_.Kill() } catch {} }
}
$bad = @($results | Where-Object { -not $_.Ok }).Count
Write-Host ("`n{0}/{1} checks passed" -f ($results.Count - $bad), $results.Count)
exit $bad
