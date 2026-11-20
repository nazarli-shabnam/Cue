# M5 key-handling checks: clipboard -> Windows Credential Manager -> request, end to end. Run with:
#   powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\run-m5b-checks.ps1
# Needs the embedded debug build (see run-m5-checks.ps1). Uses a fake model server and a FAKE key (sk-good-...); it never touches a
# real key: if a credential named Cue/llm-api-key already exists the script stops without changing anything.
# It borrows the clipboard for a moment and restores the previous text afterwards.
param([string]$Exe = "$PSScriptRoot\..\src-tauri\target\debug\cue.exe", [string]$OutDir = "$env:TEMP\cue-m5b")
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null
$Exe = (Resolve-Path $Exe).Path
$sidecarDir = (Resolve-Path (Join-Path $PSScriptRoot '..\ml-sidecar')).Path
$py = Join-Path $sidecarDir '.venv\Scripts\python.exe'
$wav = (& $py -c "import os,moonshine_voice as m;print(os.path.join(os.path.dirname(m.__file__),'assets','two_cities.wav'))")
$log = Join-Path $OutDir 'cue.log'
$fakeLog = Join-Path $OutDir 'fake-requests.log'
$target = 'Cue/llm-api-key'
function HasCred { -not ((cmdkey /list:$target 2>&1 | Out-String) -match 'NONE') }  # cmdkey prints "* NONE *" when absent
if (HasCred) { Write-Host "A credential named $target already exists (a real key?). Not touching it; remove it first to run this check."; exit 2 }

$results = @()
function Check($name, $ok, $detail = '') { $script:results += [pscustomobject]@{ Name = $name; Ok = [bool]$ok; Detail = $detail }; Write-Host ("{0,-4} {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail) }
function Wait-Log($pattern, $sec = 30) { $end = (Get-Date).AddSeconds($sec); while ((Get-Date) -lt $end) { $t = Get-Content -Raw $log -ErrorAction SilentlyContinue; if ($t -match $pattern) { return $Matches }; Start-Sleep -Milliseconds 200 }; return $null }
function Stop-Cue { Get-Process cue -ErrorAction SilentlyContinue | ForEach-Object { try { $_.Kill(); $_.WaitForExit(5000) | Out-Null } catch {} } }

# Starts cue with the given extra env vars, waits for a log pattern, stops cue, returns the match.
function Run-Cue($extraEnv, $waitFor) {
  Stop-Cue; Remove-Item $log -ErrorAction SilentlyContinue
  $set = @{ CUE_AUDIO_FILE = $wav; CUE_AUTOLISTEN = '1'; CUE_AUDIO_CHANNEL = 'remote'; CUE_AUTOASK = '1' } + $extraEnv
  foreach ($k in $set.Keys) { Set-Item "Env:$k" $set[$k] }
  $c = Start-Process -FilePath $Exe -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $OutDir 'out.log') -WindowStyle Hidden
  foreach ($k in $set.Keys) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue }
  $r = Wait-Log $waitFor 120
  try { $c.Kill(); $c.WaitForExit(5000) | Out-Null } catch {}
  $r
}

Remove-Item $fakeLog -ErrorAction SilentlyContinue
$env:FAKE_LLM_LOG = $fakeLog
$fake = Start-Process -FilePath $py -ArgumentList @('tests\fake_llm.py') -WorkingDirectory $sidecarDir -PassThru -RedirectStandardOutput (Join-Path $OutDir 'fake.out') -WindowStyle Hidden
Remove-Item Env:FAKE_LLM_LOG
$port = $null
foreach ($i in 1..50) { $t = Get-Content -Raw (Join-Path $OutDir 'fake.out') -ErrorAction SilentlyContinue; if ($t -match '"port":\s*(\d+)') { $port = $Matches[1]; break }; Start-Sleep -Milliseconds 100 }
if (-not $port) { throw 'fake model server did not start' }
$base = "http://127.0.0.1:$port/v1"

Add-Type -AssemblyName System.Windows.Forms
$oldClip = $null; try { $oldClip = Get-Clipboard -Raw -ErrorAction Stop } catch {}
try {
  # 1) no key anywhere: the ask is refused locally and nothing reaches the model service
  $r = Run-Cue @{ CUE_LLM_BASE_URL = 'https://cue-test.invalid/v1' } 'answer blocked: no API key'
  Check 'no key: the ask is blocked with a clear message' $r
  Check 'no key: nothing was sent to the model service' (-not (Test-Path $fakeLog))

  # 2) key from the clipboard goes to Credential Manager and is used for the request
  Set-Clipboard -Value 'sk-good-clipboard-1234'
  $r = Run-Cue @{ CUE_LLM_BASE_URL = $base; CUE_SET_KEY_FROM_CLIPBOARD = '1' } 'answer done id=\d+ after \d+ ms bullets=(\d+)'
  Check 'clipboard key is stored in Credential Manager' (HasCred)
  $seen = if (Test-Path $fakeLog) { Get-Content -Raw $fakeLog } else { '' }
  Check 'the stored key (not an env var) authenticated the request' ($seen -match 'auth=Bearer sk-good-clipboard-1234')
  Check 'answer completed with the stored key' ($r -and [int]$r[1] -ge 1)
  Check 'the key never appears in cue.log' (-not ((Get-Content -Raw $log) -match 'sk-good-clipboard'))

  # 3) remove it again
  Run-Cue @{ CUE_LLM_BASE_URL = 'https://cue-test.invalid/v1'; CUE_REMOVE_KEY = '1' } 'answer blocked: no API key' | Out-Null
  Check 'Remove API key deletes the credential' (-not (HasCred))

  # 4) a junk clipboard is refused and nothing is stored
  Set-Clipboard -Value 'this is not a key because it has spaces'
  Run-Cue @{ CUE_LLM_BASE_URL = 'https://cue-test.invalid/v1'; CUE_SET_KEY_FROM_CLIPBOARD = '1' } 'answer blocked: no API key' | Out-Null
  Check 'a clipboard that is not a key is refused' (-not (HasCred))
} finally {
  if (HasCred) { cmdkey /delete:$target | Out-Null }   # never leave the fake key behind
  if ($null -ne $oldClip) { Set-Clipboard -Value $oldClip } else { Set-Clipboard -Value ' ' }
  Stop-Cue
  if ($fake -and -not $fake.HasExited) { $fake.Kill() }
}
$bad = @($results | Where-Object { -not $_.Ok }).Count
Write-Host "`n$($results.Count - $bad)/$($results.Count) passed"
exit $bad
