# M3 automated checks (sidecar). Run with:  powershell -NoProfile -ExecutionPolicy Bypass -File verify\run-m3-checks.ps1
# Needs a debug build with embedded assets:  pnpm exec vite build; cd src-tauri; cargo build --features tauri/custom-protocol
# and the sidecar venv (ml-sidecar\.venv). -Packaged copies ml-sidecar\dist\cue-sidecar (from ml-sidecar\build.ps1) next to cue.exe and tests that.
# Starts cue.exe itself with CUE_SIDECAR_PROBE and reads progress from its debug log.
param([string]$Exe = "$PSScriptRoot\..\src-tauri\target\debug\cue.exe", [string]$OutDir = "$env:TEMP\cue-m3", [int]$Pings = 300, [switch]$Packaged)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null
$Exe = (Resolve-Path $Exe).Path
$log = Join-Path $OutDir 'cue.log'
$results = @()
$skip = 0  # ignore log text before this offset (the log stays open while cue runs)
function Check($name, $ok, $detail = '') { $script:results += [pscustomobject]@{ Name = $name; Ok = [bool]$ok; Detail = $detail }; Write-Host ("{0,-4} {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail) }
function Wait-Log($pattern, $sec = 30) { $end = (Get-Date).AddSeconds($sec); while ((Get-Date) -lt $end) { $t = Get-Content -Raw $log -ErrorAction SilentlyContinue; if ($t -and $t.Length -ge $script:skip) { $t = $t.Substring($script:skip) }; if ($t -match $pattern) { return $Matches } ; Start-Sleep -Milliseconds 200 }; return $null }
# All python / cue-sidecar processes below the cue process (the dev venv's python.exe is a launcher that starts the real one).
function Sidecars($ppid) {
  $all = @(Get-CimInstance Win32_Process); $seen = @($ppid); $out = @(); $grew = $true
  while ($grew) { $grew = $false; foreach ($pr in $all) { if (($seen -contains $pr.ParentProcessId) -and -not ($seen -contains $pr.ProcessId)) { $seen += $pr.ProcessId; $grew = $true; if ($pr.Name -match '^(python|cue-sidecar)') { $out += $pr } } } }
  $out  # not `, $out`: a wrapped array would defeat the Where-Object filters below
}
function Start-Cue {
  Remove-Item $log -ErrorAction SilentlyContinue
  $env:CUE_SIDECAR_PROBE = "$Pings"
  $p = Start-Process -FilePath $Exe -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $OutDir 'out.log') -WindowStyle Hidden
  Remove-Item Env:CUE_SIDECAR_PROBE
  $p
}

$bundle = Join-Path (Split-Path $Exe) 'cue-sidecar'
if ($Packaged) {
  $src = Join-Path $PSScriptRoot '..\ml-sidecar\dist\cue-sidecar'
  if (-not (Test-Path $src)) { throw 'run ml-sidecaruild.ps1 first' }
  Copy-Item -Recurse -Force $src $bundle
} elseif (Test-Path $bundle) { Remove-Item -Recurse -Force $bundle }  # a stale bundle would shadow the venv
Get-Process cue -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "Stopping stale cue $($_.Id)"; $_.Kill() }
$cue = Start-Cue
try {
  $ready = Wait-Log 'sidecar ready'
  Check 'sidecar starts and handshakes' $ready
  $rtt = Wait-Log 'sidecar ping rtt n=\d+ p50=(\d+)us p95=(\d+)us max=(\d+)us' 60
  if ($rtt) { Check 'ping round trip p95 < 5 ms' ([int]$rtt[2] -lt 5000) "p50=$($rtt[1])us p95=$($rtt[2])us max=$($rtt[3])us" } else { Check 'ping round trip measured' $false }
  $c = Wait-Log 'sidecar cancel-older (ok|FAILED)'
  Check 'newer request cancels older of same kind' ($c -and $c[1] -eq 'ok')

  $kids = @(Sidecars $cue.Id)
  Check 'sidecar process running under cue' ($kids.Count -ge 1) "count=$($kids.Count)"
  $cmdlines = ($kids | ForEach-Object { $_.CommandLine }) -join ' '
  Check 'no token in the sidecar command line' ($cmdlines -and $cmdlines -notmatch '[0-9a-f]{32}')

  # supervisor restarts a sidecar that dies
  if ($kids.Count) {
    $skip = (Get-Content -Raw $log).Length; $kids | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
    $down = Wait-Log 'sidecar down'
    $up = Wait-Log 'sidecar ready' 40
    Check 'sidecar restarts after it dies' ($down -and $up)
    $kids = @(Sidecars $cue.Id)
    Check 'new sidecar process after restart' ($kids.Count -ge 1) "count=$($kids.Count)"
  }

  # hard-kill the app: Job Object must take the sidecar with it
  $pids = @($kids | ForEach-Object { $_.ProcessId })
  Stop-Process -Id $cue.Id -Force
  $gone = $false
  foreach ($i in 1..30) { if (-not ($pids | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })) { $gone = $true; break }; Start-Sleep -Milliseconds 100 }
  Check 'no orphan sidecar after killing cue.exe' ($gone -and $pids.Count -gt 0)
} finally {
  if ($Packaged -and (Test-Path $bundle)) { Start-Sleep -Milliseconds 500; Remove-Item -Recurse -Force $bundle -ErrorAction SilentlyContinue }
  if ($cue -and -not $cue.HasExited) { $cue.Kill() }
}
$bad = @($results | Where-Object { -not $_.Ok }).Count
Write-Host "`n$($results.Count - $bad)/$($results.Count) passed"
exit $bad
