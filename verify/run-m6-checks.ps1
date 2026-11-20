# M6 live check: the Rust UI Automation module finds Notepad's File menu where the tutorial measured it.
#   powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\run-m6-checks.ps1
# Needs the embedded debug build:  pnpm exec vite build; cd src-tauri; cargo build --features tauri/custom-protocol
# Opens its own Notepad window (and closes only that one), starts cue with CUE_UIA_PROBE and reads the result from its log.
param([string]$Exe = "$PSScriptRoot\..\src-tauri\target\debug\cue.exe", [string]$OutDir = "$env:TEMP\cue-m6", [int[]]$Expected = @(5, 41, 41, 32), [int]$Tol = 2)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null
$Exe = (Resolve-Path $Exe).Path
$log = Join-Path $OutDir 'cue.log'
$results = @()
function Check($name, $ok, $detail = '') { $script:results += [pscustomobject]@{ Name = $name; Ok = [bool]$ok; Detail = $detail }; Write-Host ("{0,-4} {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail) }

Get-Process cue -ErrorAction SilentlyContinue | ForEach-Object { try { $_.Kill(); $_.WaitForExit(3000) } catch {} }
if (Get-Process notepad -ErrorAction SilentlyContinue) { throw 'Notepad is already running. Close it (and save your work) first; this check opens and closes its own window.' }
$t0 = Get-Date
$np = Start-Process notepad.exe -PassThru
Start-Sleep -Seconds 3
$cfg = Join-Path $OutDir 'config'; Remove-Item -Recurse -Force $cfg -ErrorAction SilentlyContinue
$cue = $null
try {
  Remove-Item $log -ErrorAction SilentlyContinue
  $env:CUE_UIA_PROBE = 'notepad.exe|Click the File menu'; $env:CUE_CONFIG_DIR = $cfg
  $cue = Start-Process -FilePath $Exe -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $OutDir 'out.log') -WindowStyle Hidden
  Remove-Item Env:CUE_UIA_PROBE, Env:CUE_CONFIG_DIR
  $m = $null
  $end = (Get-Date).AddSeconds(30)
  while ((Get-Date) -lt $end -and -not $m) {
    $t = Get-Content -Raw $log -ErrorAction SilentlyContinue
    if ($t -match "uia probe: elements=(\d+) cold_ms=(\d+) ms=(\d+) best='([^']*)' score=([\d.]+) rel=\[(-?\d+),(-?\d+),(-?\d+),(-?\d+)\]") { $m = $Matches } elseif ($t -match 'uia probe: (no window|error|elements=\d+ cold_ms=\d+ ms=\d+ no match)') { $m = @{ fail = $Matches[1] }; break }
    Start-Sleep -Milliseconds 300
  }
  Check 'probe produced a match' ($m -and -not $m.fail) $(if ($m -and $m.fail) { $m.fail } else { '' })
  if ($m -and -not $m.fail) {
    Check 'best match is "File"' ($m[4] -eq 'File') "name=$($m[4]) score=$($m[5])"
    $rel = @([int]$m[6], [int]$m[7], [int]$m[8], [int]$m[9])
    $ok = $true; for ($i = 0; $i -lt 4; $i++) { if ([math]::Abs($rel[$i] - $Expected[$i]) -gt $Tol) { $ok = $false } }
    Check "rect equals the tutorial's measured [$($Expected -join ',')] (+-$Tol)" $ok "got [$($rel -join ',')] from $($m[1]) elements"
    Check 'warm walk + cache under 200 ms' ([int]$m[3] -lt 200) "warm $($m[3]) ms, cold $($m[2]) ms (debug build)"
  }
} finally {
  if ($cue) { try { $cue.Kill(); $cue.WaitForExit(3000) } catch {} }
  Get-Process notepad -ErrorAction SilentlyContinue | Where-Object { $_.StartTime -gt $t0 } | ForEach-Object { try { $_.Kill() } catch {} }
}
$bad = @($results | Where-Object { -not $_.Ok }).Count
Write-Host ("`n{0}/{1} checks passed" -f ($results.Count - $bad), $results.Count)
exit $bad
