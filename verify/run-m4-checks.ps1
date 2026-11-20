# M4 automated checks (live transcription). Run with:  powershell -NoProfile -ExecutionPolicy Bypass -File verify\run-m4-checks.ps1
# Needs a debug build with embedded assets:  pnpm exec vite build; cd src-tauri; cargo build --features tauri/custom-protocol
# and the sidecar venv with moonshine-voice installed (ml-sidecar\requirements.txt). The first run downloads the ~45 MB model.
# Starts cue.exe with CUE_AUDIO_FILE (a wav played in real time instead of the mic/speakers) and CUE_AUTOLISTEN, reads
# progress from cue's debug log (no transcript text is logged) and measures the sidecar's CPU and memory while it works.
# -Packaged copies ml-sidecar\dist\cue-sidecar (from ml-sidecaruild.ps1) next to cue.exe and tests that instead of the venv.
# Round 1 plays continuous speech (worst case); round 2 plays low-level noise (idle listening).
param([string]$Exe = "$PSScriptRoot\..\src-tauri\target\debug\cue.exe", [string]$OutDir = "$env:TEMP\cue-m4", [int]$Seconds = 25, [switch]$Packaged)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null
$Exe = (Resolve-Path $Exe).Path
$py = (Resolve-Path (Join-Path $PSScriptRoot '..\ml-sidecar\.venv\Scripts\python.exe')).Path
$speech = (& $py -c "import os,moonshine_voice as m;print(os.path.join(os.path.dirname(m.__file__),'assets','two_cities.wav'))")
$noise = Join-Path $OutDir 'noise.wav'
& $py -c "import wave,sys,numpy as np;w=wave.open(sys.argv[1],'wb');w.setnchannels(1);w.setsampwidth(2);w.setframerate(16000);w.writeframes((np.random.randn(16000*60)*60).astype('<i2').tobytes());w.close()" $noise
$log = Join-Path $OutDir 'cue.log'
$bundle = Join-Path (Split-Path $Exe) 'cue-sidecar'
if ($Packaged) {
  $src = Join-Path $PSScriptRoot '..\ml-sidecar\dist\cue-sidecar'
  if (-not (Test-Path $src)) { throw 'run ml-sidecaruild.ps1 first' }
  Copy-Item -Recurse -Force $src $bundle
} elseif (Test-Path $bundle) { Remove-Item -Recurse -Force $bundle }  # a stale bundle would shadow the venv
$results = @()
function Check($name, $ok, $detail = '') { $script:results += [pscustomobject]@{ Name = $name; Ok = [bool]$ok; Detail = $detail }; Write-Host ("{0,-4} {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail) }
function Wait-Log($pattern, $sec = 30) { $end = (Get-Date).AddSeconds($sec); while ((Get-Date) -lt $end) { $t = Get-Content -Raw $log -ErrorAction SilentlyContinue; if ($t -match $pattern) { return $Matches }; Start-Sleep -Milliseconds 200 }; return $null }
function Tree($rootPid) {
  $all = @(Get-CimInstance Win32_Process); $seen = @($rootPid); $out = @(); $grew = $true
  while ($grew) { $grew = $false; foreach ($pr in $all) { if (($seen -contains $pr.ParentProcessId) -and -not ($seen -contains $pr.ProcessId)) { $seen += $pr.ProcessId; $grew = $true; $out += $pr } } }
  $out  # not `, $out`: a wrapped array would defeat the Where-Object filters below
}
function CpuSum($kids) { (@($kids | ForEach-Object { Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue }) | Measure-Object -Property CPU -Sum).Sum }
# Summed private working set of the processes in MB (shared DLL pages are not counted twice).
function PrivateMB($kids) {
  $ids = @($kids | ForEach-Object { $_.ProcessId })
  $rows = @(Get-CimInstance Win32_PerfRawData_PerfProc_Process | Where-Object { $ids -contains $_.IDProcess })
  [math]::Round((($rows | Measure-Object -Property WorkingSetPrivate -Sum).Sum) / 1MB, 0)
}

# Starts cue on a wav, waits for listening, measures, returns the log text, peak memory (MB), CPU % of one core.
function Run-Round($wav, $label, [switch]$KillAtEnd) {
  Get-Process cue -ErrorAction SilentlyContinue | ForEach-Object { $_.Kill() }
  Remove-Item $log -ErrorAction SilentlyContinue
  $env:CUE_AUDIO_FILE = $wav; $env:CUE_AUTOLISTEN = '1'; $env:CUE_AUDIO_CHANNEL = 'remote'
  $cue = Start-Process -FilePath $Exe -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $OutDir 'out.log') -WindowStyle Hidden
  Remove-Item Env:CUE_AUDIO_FILE, Env:CUE_AUTOLISTEN, Env:CUE_AUDIO_CHANNEL
  $m = [ordered]@{ Cue = $cue }
  try {
    Check "$label sidecar ready" (Wait-Log 'sidecar ready' 30)
    Check "$label model loads, listening starts" (Wait-Log 'audio listening' 90)
    $kids = @(Tree $cue.Id | Where-Object { $_.Name -match '^(python|cue-sidecar)' })
    $cpu0 = CpuSum $kids; $lastCpu = $cpu0; $bucket = 0; $t0 = Get-Date; $peak = 0
    while (((Get-Date) - $t0).TotalSeconds -lt $Seconds) {
      if ((((Get-Date) - $t0).TotalSeconds - $bucket * 5) -ge 5) {
        $c = CpuSum $kids; $ws = PrivateMB $kids  # sampled every 5 s: the WMI query is not free
        if ($ws -gt $peak) { $peak = $ws }
        $bucket++; Write-Host ("info: {0} cpu in last 5 s window: {1:N0}% (private {2} MB)" -f $label, (100 * ($c - $lastCpu) / 5), $ws); $lastCpu = $c }
      Start-Sleep -Milliseconds 250
    }
    $m.Peak = $peak
    $m.Cpu = [math]::Round(100 * ((CpuSum $kids) - $cpu0) / ((Get-Date) - $t0).TotalSeconds, 1)
    $m.Text = Get-Content -Raw $log
    if ($KillAtEnd) {
      $pids = @(Tree $cue.Id | ForEach-Object { $_.ProcessId })
      Stop-Process -Id $cue.Id -Force
      $gone = $false
      foreach ($i in 1..40) { if (-not ($pids | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })) { $gone = $true; break }; Start-Sleep -Milliseconds 100 }
      Check 'no orphan sidecar after killing cue.exe while listening' ($gone -and $pids.Count -gt 0)
    }
  } finally { if (-not $cue.HasExited) { $cue.Kill() } }
  [pscustomobject]$m
}

$r = Run-Round $speech 'speech:'
$finals = ([regex]::Matches($r.Text, 'transcript final "remote"')).Count
$interims = ([regex]::Matches($r.Text, 'transcript interim "remote"')).Count
Check 'interim and final lines arrive as "remote"' ($finals -ge 3 -and $interims -ge 3) "interim=$interims final=$finals"
Check 'no "me" lines from a remote-only source' (-not ($r.Text -match 'transcript \w+ "me"'))
Check 'sidecar memory <= 400 MB while transcribing' ($r.Peak -le 400) ("peak {0:N0} MB (private working set, whole tree)" -f $r.Peak)
Write-Host "info: continuous speech costs $($r.Cpu)% of one core (worst case; real meetings have pauses)"
Check 'continuous speech stays under 35% of one core' ($r.Cpu -le 35) "avg $($r.Cpu)%"
$first = [regex]::Match($r.Text, 'transcript interim "remote" t_ms=(\d+)')
if ($first.Success) { Write-Host "info: first interim text at t_ms=$($first.Groups[1].Value) of the file" }

$r2 = Run-Round $noise 'idle:' -KillAtEnd
Check 'idle listening (noise floor) <= 10% of one core' ($r2.Cpu -le 10) "avg $($r2.Cpu)%"
Check 'no transcript lines from noise' (-not ($r2.Text -match 'transcript (final|interim)'))

if ($Packaged -and (Test-Path $bundle)) { Start-Sleep -Milliseconds 500; Remove-Item -Recurse -Force $bundle -ErrorAction SilentlyContinue }
# Round 3: a user-bound Ctrl+Alt+L hotkey starts and stops listening (no CUE_AUTOLISTEN). It is unbound by default (the HUD has a
# button), so this round uses a throwaway config folder that binds it.
$cfg = Join-Path $OutDir 'config'; New-Item -ItemType Directory -Force $cfg | Out-Null
Set-Content -Path (Join-Path $cfg 'settings.json') -Value '{"hotkeys":{"listen_toggle":"Ctrl+Alt+L"}}' -Encoding ASCII
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class Keys4 {
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  public static void Chord(byte[] mods, byte key) {
    foreach (var m in mods) keybd_event(m, 0, 0, UIntPtr.Zero);
    keybd_event(key, 0, 0, UIntPtr.Zero); keybd_event(key, 0, 2, UIntPtr.Zero);
    foreach (var m in mods) keybd_event(m, 0, 2, UIntPtr.Zero);
  }
}
'@
Get-Process cue -ErrorAction SilentlyContinue | ForEach-Object { try { $_.Kill(); $_.WaitForExit(5000) | Out-Null } catch {} }
Remove-Item $log -ErrorAction SilentlyContinue
$env:CUE_AUDIO_FILE = $noise; $env:CUE_AUDIO_CHANNEL = 'remote'; $env:CUE_CONFIG_DIR = $cfg
$cue = Start-Process -FilePath $Exe -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $OutDir 'out.log') -WindowStyle Hidden
Remove-Item Env:CUE_AUDIO_FILE, Env:CUE_AUDIO_CHANNEL, Env:CUE_CONFIG_DIR
try {
  Start-Sleep -Seconds 3
  [Keys4]::Chord(@(0x11, 0x12), 0x4C)   # Ctrl+Alt+L
  Check 'a bound hotkey (Ctrl+Alt+L) starts listening' (Wait-Log 'audio listening' 90)
  [Keys4]::Chord(@(0x11, 0x12), 0x4C)
  Check 'and stops it' (Wait-Log 'audio stopped' 15)
} finally { try { $cue.Kill() } catch {} }

$bad = @($results | Where-Object { -not $_.Ok }).Count
Write-Host "`n$($results.Count - $bad)/$($results.Count) passed"
exit $bad
