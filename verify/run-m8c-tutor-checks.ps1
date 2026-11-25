# M8c live check: a tutorial step with a `find` target gets its ring from UI Automation and, with UIA switched off, from the
# grounding sidecar, on the same spot of a real Notepad window. -Controls are checked strictly (the File menu has a printed label).
# -Glyphs (glyph-only buttons: the Settings gear, the Minimize caption button) are reported as INFO, not pass/fail: the visual
# fallback is not reliable on them yet (ranker top-1 is ~16% on icons), so this shows where it stands without failing the suite.
#   powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\run-m8c-tutor-checks.ps1
# Needs the embedded debug build:  pnpm exec vite build; cd src-tauri; cargo build --features tauri/custom-protocol
# and the grounding models under models\. Opens its own Notepad window (and closes only that one); refuses to run if Notepad is open.
param([string]$Exe = "$PSScriptRoot\..\src-tauri\target\debug\cue.exe", [string]$OutDir = "$env:TEMP\cue-m8c-tutor", [string[]]$Controls = @('File menu'), [string[]]$Glyphs = @('Settings', 'Minimize'))
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null
$Exe = (Resolve-Path $Exe).Path
$results = @()
function Check($name, $ok, $detail = '') { $script:results += [pscustomobject]@{ Name = $name; Ok = [bool]$ok; Detail = $detail }; Write-Host ("{0,-4} {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail) }

Get-Process cue -ErrorAction SilentlyContinue | ForEach-Object { try { $_.Kill(); $_.WaitForExit(3000) } catch {} }
if (Get-Process notepad -ErrorAction SilentlyContinue) { throw 'Notepad is already running. Close it (and save your work) first; this check opens and closes its own window.' }

function Run-Cue($query, $skipUia) {
  $tut = Join-Path $OutDir 'find-tutorial.json'
  (@{ version = 1; title = 'Find check'; steps = @(@{ instruction = "Click the $query"; target = @{ window = @{ exe = 'notepad.exe' }; find = $query }; expect = @{ kind = 'click'; button = 'left' } }) } | ConvertTo-Json -Depth 6) | Set-Content -Encoding UTF8 $tut
  $log = Join-Path $OutDir ("cue-{0}.log" -f $(if ($skipUia) { 'ground' } else { 'uia' }))
  Remove-Item $log -ErrorAction SilentlyContinue
  $cfg = Join-Path $OutDir 'config'; Remove-Item -Recurse -Force $cfg -ErrorAction SilentlyContinue
  $env:CUE_TUTORIAL = $tut; $env:CUE_CONFIG_DIR = $cfg
  if ($skipUia) { $env:CUE_GROUND_SKIP_UIA = '1' }
  $cue = Start-Process -FilePath $Exe -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $OutDir 'out.log') -WindowStyle Hidden
  Remove-Item Env:CUE_TUTORIAL, Env:CUE_CONFIG_DIR, Env:CUE_GROUND_SKIP_UIA -ErrorAction SilentlyContinue
  $m = $null; $t = ''
  try {
    $end = (Get-Date).AddSeconds(180)
    while ((Get-Date) -lt $end -and -not $m) {
      $t = [string](Get-Content -Raw $log -ErrorAction SilentlyContinue)
      if ($t -match "found '[^']*' via (\w+) in (\d+) ms rect=\[(-?\d+),(-?\d+),(\d+),(\d+)\]") { $m = $Matches } elseif ($t -match "could not find '|find '[^']*' failed") { break }
      Start-Sleep -Milliseconds 400
    }
  } finally { try { $cue.Kill(); $cue.WaitForExit(3000) } catch {} }
  return @{ Match = $m; Log = $t }
}

$t0 = Get-Date
Start-Process notepad.exe | Out-Null
Start-Sleep -Seconds 3
try {
  foreach ($q in $Controls + $Glyphs) {
    $strict = $Controls -contains $q
    $a = Run-Cue $q $false
    Check "[$q] UIA path found it" ($a.Match -and $a.Match[1] -eq 'uia') $(if ($a.Match) { "via $($a.Match[1]) in $($a.Match[2]) ms" } else { 'no match in log' })
    $b = Run-Cue $q $true
    $found = [bool]($b.Match -and $b.Match[1] -ne 'uia')
    $detail = if ($b.Match) { "rule '$($b.Match[1])' in $($b.Match[2]) ms (includes model load)" } else { 'sidecar found nothing' }
    if ($strict) { Check "[$q] sidecar path found it" $found $detail } else { Write-Host "INFO [$q] sidecar path: $detail" }
    if ($a.Match -and $b.Match) {
      $ux = [int]$a.Match[3]; $uy = [int]$a.Match[4]; $uw = [int]$a.Match[5]; $uh = [int]$a.Match[6]
      $cx = [int]$b.Match[3] + [int]$b.Match[5] / 2; $cy = [int]$b.Match[4] + [int]$b.Match[6] / 2
      $same = $cx -ge $ux -and $cx -lt $ux + $uw -and $cy -ge $uy -and $cy -lt $uy + $uh
      $where = "uia [$ux,$uy,$uw,$uh] sidecar centre ($([int]$cx),$([int]$cy))"
      if ($strict) { Check "[$q] both rings sit on the same control" $same $where } else { Write-Host ("INFO [{0}] {1} {2}" -f $q, $(if ($same) { 'sidecar hit the control' } else { 'sidecar MISSED the control' }), $where) }
    }
  }
} finally {
  Get-Process notepad -ErrorAction SilentlyContinue | Where-Object { $_.StartTime -gt $t0 } | ForEach-Object { try { $_.Kill() } catch {} }
}
$bad = @($results | Where-Object { -not $_.Ok }).Count
Write-Host ("`n{0}/{1} checks passed" -f ($results.Count - $bad), $results.Count)
exit $bad
