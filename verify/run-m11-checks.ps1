# M11 live check: "plan a walkthrough" against a fake model server (no real key). Notepad is in front; cue asks the sidecar's
# `plan` request, the fake server answers with a canned 3-step plan, the runner starts it and step 1 is found by UI Automation.
# Also checks what was sent to the model (app name and control labels, never the window title or tab names) and that an
# unreachable model service produces an error, not a crash, and that a first plan naming a missing control is re-planned once by
# itself (no click on the pill; debug-only CUE_GROUND_MISS forces the miss, since the visual fallback guesses a box for any label): two model requests, then the second plan's step 1 is found.
#   powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\run-m11-checks.ps1
# Needs the embedded debug build:  pnpm exec vite build; cd src-tauri; cargo build --features tauri/custom-protocol
# `CUE_AUTOPLAN=<exe>|<question>` names the app, so the check does not depend on which window is in front.
# Opens its own Notepad window (and closes only that one); refuses to run if Notepad is open. Answer quality with a real model is not tested.
param([string]$Exe = "$PSScriptRoot\..\src-tauri\target\debug\cue.exe", [string]$OutDir = "$env:TEMP\cue-m11")
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null
$Exe = (Resolve-Path $Exe).Path
$py = (Resolve-Path "$PSScriptRoot\..\ml-sidecar\.venv\Scripts\python.exe").Path
$fake = (Resolve-Path "$PSScriptRoot\..\ml-sidecar\tests\fake_llm.py").Path
$results = @()
function Check($name, $ok, $detail = '') { $script:results += [pscustomobject]@{ Name = $name; Ok = [bool]$ok; Detail = $detail }; Write-Host ("{0,-4} {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail) }

Get-Process cue -ErrorAction SilentlyContinue | ForEach-Object { try { $_.Kill(); $_.WaitForExit(3000) } catch {} }
# a packaged sidecar left next to the debug exe by a -Packaged run would shadow the venv (and lack newer requests)
$bundle = Join-Path (Split-Path $Exe) 'cue-sidecar'
if (Test-Path $bundle) { Remove-Item -Recurse -Force $bundle }
if (Get-Process notepad -ErrorAction SilentlyContinue) { throw 'Notepad is already running. Close it (and save your work) first; this check opens and closes its own window.' }

$plan = @{ title = 'Save a file'; steps = @(
  @{ instruction = 'Open the File menu'; target = @{ find = 'File' }; expect = @{ kind = 'click' } },
  @{ instruction = 'Choose Save as'; target = @{ find = 'Save as' }; expect = @{ kind = 'click' } },
  @{ instruction = 'Press Ctrl+S'; expect = @{ kind = 'hotkey'; keys = 'Ctrl+S' } }) }
$replies = Join-Path $OutDir 'replies.json'; $bodies = Join-Path $OutDir 'bodies.jsonl'
Remove-Item $bodies -ErrorAction SilentlyContinue
(ConvertTo-Json -InputObject @(, ($plan | ConvertTo-Json -Depth 8 -Compress)) -Compress) | Set-Content -Encoding UTF8 $replies

function Run-Cue($baseUrl, $seconds, $pattern) {
  $log = Join-Path $OutDir 'cue.log'; Remove-Item $log -ErrorAction SilentlyContinue
  $cfg = Join-Path $OutDir 'config'; Remove-Item -Recurse -Force $cfg -ErrorAction SilentlyContinue
  $env:CUE_AUTOPLAN = 'notepad.exe|walk me through saving a file'; $env:CUE_LLM_BASE_URL = $baseUrl; $env:CUE_API_KEY = 'sk-good-test-key'; $env:CUE_CONFIG_DIR = $cfg; $env:CUE_GROUND_MISS = 'Zq Nonexistent'
  $cue = Start-Process -FilePath $Exe -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $OutDir 'out.log') -WindowStyle Hidden
  Remove-Item Env:CUE_AUTOPLAN, Env:CUE_LLM_BASE_URL, Env:CUE_API_KEY, Env:CUE_CONFIG_DIR, Env:CUE_GROUND_MISS
  $t = ''
  try {
    $end = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $end) {
      $t = [string](Get-Content -Raw $log -ErrorAction SilentlyContinue)
      if ($t -match $pattern) { break }
      Start-Sleep -Milliseconds 400
    }
    Start-Sleep -Seconds 1
    $t = [string](Get-Content -Raw $log -ErrorAction SilentlyContinue)
    return @{ Log = $t; Alive = (-not $cue.HasExited) }
  } finally { try { $cue.Kill(); $cue.WaitForExit(3000) } catch {} }
}

$srv = $null
$t0 = Get-Date
try {
  $env:FAKE_LLM_REPLIES = $replies; $env:FAKE_LLM_BODIES = $bodies
  $psi = [Diagnostics.ProcessStartInfo]::new($py, "`"$fake`""); $psi.RedirectStandardOutput = $true; $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true
  $srv = [Diagnostics.Process]::Start($psi)
  Remove-Item Env:FAKE_LLM_REPLIES, Env:FAKE_LLM_BODIES
  $port = ($srv.StandardOutput.ReadLine() | ConvertFrom-Json).port

  Start-Process notepad.exe | Out-Null
  Start-Sleep -Seconds 3

  $r = Run-Cue "http://127.0.0.1:$port/v1" 60 "found 'File' via"
  Check 'plan arrived and was valid' ($r.Log -match 'plan ready: 3 steps') ($r.Log -split "`n" | Where-Object { $_ -match 'plan (ready|failed)' } | Select-Object -First 1)
  Check 'the walkthrough started on step 1 of 3' ($r.Log -match 'step 1/3')
  Check 'step 1 was found by UI Automation' ($r.Log -match "found 'File' via uia")
  $sent = if (Test-Path $bodies) { Get-Content -Raw $bodies } else { '' }
  Check 'one model request was made' (@($sent -split "`n" | Where-Object { $_.Trim() }).Count -eq 1)
  Check 'the app name and control labels were sent' ($sent -match 'notepad\.exe' -and $sent -match '"name\\": \\"File\\"')
  Check 'no window title or tab name was sent' (-not ($sent -match 'Untitled'))

  # Automatic re-plan: the first plan's step 1 names a control that does not exist; the second plan is the good one.
  try { $srv.Kill(); [void]$srv.WaitForExit(3000) } catch {}
  $badPlan = @{ title = 'Save a file'; steps = @(
    @{ instruction = 'Open the Zq menu'; target = @{ find = 'Zq Nonexistent Menu'; }; expect = @{ kind = 'click' } }) }
  (ConvertTo-Json -InputObject @(($badPlan | ConvertTo-Json -Depth 8 -Compress), ($plan | ConvertTo-Json -Depth 8 -Compress)) -Compress) | Set-Content -Encoding UTF8 $replies
  Remove-Item $bodies -ErrorAction SilentlyContinue
  $env:FAKE_LLM_REPLIES = $replies; $env:FAKE_LLM_BODIES = $bodies
  $srv = [Diagnostics.Process]::Start($psi)
  Remove-Item Env:FAKE_LLM_REPLIES, Env:FAKE_LLM_BODIES
  $port = ($srv.StandardOutput.ReadLine() | ConvertFrom-Json).port
  $a = Run-Cue "http://127.0.0.1:$port/v1" 120 "found 'File' via"
  $sent = if (Test-Path $bodies) { Get-Content -Raw $bodies } else { '' }
  Set-Content -Encoding UTF8 (Join-Path $OutDir 'replan.log') $a.Log
  Check 'a missing control triggers one automatic re-plan' ($a.Log -match 're-planning once automatically')
  Check 'the second plan started and its step 1 was found' ($a.Log -match "found 'File' via")
  Check 'exactly two model requests (no re-plan loop)' (@($sent -split "`n" | Where-Object { $_.Trim() }).Count -eq 2)

  $dead = Run-Cue 'http://127.0.0.1:9/v1' 25 'plan failed'
  Check 'an unreachable model gives an error, not a crash' ($dead.Log -match 'plan failed' -and $dead.Alive) ($dead.Log -split "`n" | Where-Object { $_ -match 'plan failed' } | Select-Object -First 1)
} finally {
  if ($srv) { try { $srv.Kill() } catch {} }
  Get-Process notepad -ErrorAction SilentlyContinue | Where-Object { $_.StartTime -gt $t0 } | ForEach-Object { try { $_.Kill() } catch {} }
}
$bad = @($results | Where-Object { -not $_.Ok }).Count
Write-Host ("`n{0}/{1} checks passed" -f ($results.Count - $bad), $results.Count)
exit $bad
