# M5 automated checks (LLM answers). Run with:  powershell -NoProfile -ExecutionPolicy Bypass -File verify\run-m5-checks.ps1 [-Packaged]
# Needs a debug build with embedded assets:  pnpm exec vite build; cd src-tauri; cargo build --features tauri/custom-protocol
# and the sidecar venv (ml-sidecar\requirements.txt). No real key or network: a local fake OpenAI-compatible server
# (ml-sidecar\tests\fake_llm.py) answers. -Packaged copies ml-sidecar\dist\cue-sidecar (from ml-sidecar\build.ps1) next to cue.exe.
# cue is started with CUE_AUDIO_FILE + CUE_AUTOLISTEN (a wav plays instead of the mic) and CUE_AUTOASK (asks about the first
# finished remote line). Progress comes from cue's debug log, which never contains transcript or answer text.
param([string]$Exe = "$PSScriptRoot\..\src-tauri\target\debug\cue.exe", [string]$OutDir = "$env:TEMP\cue-m5", [switch]$Packaged)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null
$Exe = (Resolve-Path $Exe).Path
$sidecarDir = (Resolve-Path (Join-Path $PSScriptRoot '..\ml-sidecar')).Path
$py = Join-Path $sidecarDir '.venv\Scripts\python.exe'
$wav = (& $py -c "import os,moonshine_voice as m;print(os.path.join(os.path.dirname(m.__file__),'assets','two_cities.wav'))")
$log = Join-Path $OutDir 'cue.log'
$bundle = Join-Path (Split-Path $Exe) 'cue-sidecar'
if ($Packaged) {
  $src = Join-Path $sidecarDir 'dist\cue-sidecar'
  if (-not (Test-Path $src)) { throw 'run ml-sidecar\build.ps1 first' }
  Copy-Item -Recurse -Force $src $bundle
} elseif (Test-Path $bundle) { Remove-Item -Recurse -Force $bundle }  # a stale bundle would shadow the venv
$results = @()
function Check($name, $ok, $detail = '') { $script:results += [pscustomobject]@{ Name = $name; Ok = [bool]$ok; Detail = $detail }; Write-Host ("{0,-4} {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail) }
function Wait-Log($pattern, $sec = 30) { $end = (Get-Date).AddSeconds($sec); while ((Get-Date) -lt $end) { $t = Get-Content -Raw $log -ErrorAction SilentlyContinue; if ($t -match $pattern) { return $Matches }; Start-Sleep -Milliseconds 200 }; return $null }
function Tree($rootPid) {
  $all = @(Get-CimInstance Win32_Process); $seen = @($rootPid); $out = @(); $grew = $true
  while ($grew) { $grew = $false; foreach ($pr in $all) { if (($seen -contains $pr.ParentProcessId) -and -not ($seen -contains $pr.ProcessId)) { $seen += $pr.ProcessId; $grew = $true; $out += $pr } } }
  $out  # not `, $out`: a wrapped array would defeat Where-Object filters
}

# fake model server
$fake = Start-Process -FilePath $py -ArgumentList @('tests\fake_llm.py') -WorkingDirectory $sidecarDir -PassThru -RedirectStandardOutput (Join-Path $OutDir 'fake.out') -WindowStyle Hidden
$port = $null
foreach ($i in 1..50) { $t = Get-Content -Raw (Join-Path $OutDir 'fake.out') -ErrorAction SilentlyContinue; if ($t -match '"port":\s*(\d+)') { $port = $Matches[1]; break }; Start-Sleep -Milliseconds 100 }
if (-not $port) { throw 'fake model server did not start' }

function Run-Round($key, $label, [switch]$KillAtEnd) {
  Get-Process cue -ErrorAction SilentlyContinue | ForEach-Object { $_.Kill() }
  Remove-Item $log -ErrorAction SilentlyContinue
  $env:CUE_AUDIO_FILE = $wav; $env:CUE_AUTOLISTEN = '1'; $env:CUE_AUDIO_CHANNEL = 'remote'; $env:CUE_AUTOASK = '1'
  $env:CUE_LLM_BASE_URL = "http://127.0.0.1:$port/v1"; $env:CUE_API_KEY = $key
  $cue = Start-Process -FilePath $Exe -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $OutDir 'out.log') -WindowStyle Hidden
  Remove-Item Env:CUE_AUDIO_FILE, Env:CUE_AUTOLISTEN, Env:CUE_AUDIO_CHANNEL, Env:CUE_AUTOASK, Env:CUE_LLM_BASE_URL, Env:CUE_API_KEY
  try {
    Check "$label sidecar ready" (Wait-Log 'sidecar ready' 30)
    $first = Wait-Log 'answer first id=\d+ after (\d+) ms bullets=(\d+)' 120
    $done = Wait-Log 'answer done id=\d+ after (\d+) ms bullets=(\d+)\s+\[cue\] answer error=(\w+)' 60
    $kids = @(Tree $cue.Id | Where-Object { $_.Name -match '^(python|cue-sidecar)' })
    $cmd = ($kids | ForEach-Object { $_.CommandLine }) -join ' '
    Check "$label key is not on any sidecar command line" ($kids.Count -ge 1 -and $cmd -notmatch [regex]::Escape($key))
    Check "$label key is not in cue's log" (-not ((Get-Content -Raw $log) -match [regex]::Escape($key)))
    if ($KillAtEnd) {
      $pids = @(Tree $cue.Id | ForEach-Object { $_.ProcessId })
      Stop-Process -Id $cue.Id -Force
      $gone = $false
      foreach ($i in 1..40) { if (-not ($pids | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })) { $gone = $true; break }; Start-Sleep -Milliseconds 100 }
      Check "$label no orphan sidecar after killing cue.exe" ($gone -and $pids.Count -gt 0)
    }
    [pscustomobject]@{ First = $first; Done = $done }
  } finally { if (-not $cue.HasExited) { $cue.Kill() } }
}

try {
  $r = Run-Round 'sk-good' 'good key:'
  Check 'answer text starts arriving' ($r.First) $(if ($r.First) { "first bullets after $($r.First[1]) ms (includes the fake server's 20 ms chunk delay)" })
  Check 'first bullets within 1.5 s of asking' ($r.First -and [int]$r.First[1] -le 1500)
  Check 'answer completes with 2 bullets and no error' ($r.Done -and $r.Done[2] -eq '2' -and $r.Done[3] -eq 'false')
  $r2 = Run-Round 'sk-bad' 'bad key:' -KillAtEnd
  Check 'rejected key ends with an error, not a hang' ($r2.Done -and $r2.Done[3] -eq 'true')
} finally {
  if ($fake -and -not $fake.HasExited) { $fake.Kill() }
  if ($Packaged -and (Test-Path $bundle)) { Start-Sleep -Milliseconds 500; Remove-Item -Recurse -Force $bundle -ErrorAction SilentlyContinue }
}
$bad = @($results | Where-Object { -not $_.Ok }).Count
Write-Host "`n$($results.Count - $bad)/$($results.Count) passed"
exit $bad
