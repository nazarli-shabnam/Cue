# Screenshots of the HUD states, for looking at them. Run with:  powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\shoot-hud.ps1
# Needs a debug build with embedded assets (pnpm exec vite build; cd src-tauri; cargo build --features tauri/custom-protocol).
# Starts cue with CUE_UNPROTECTED=1 (otherwise the HUD is invisible to screenshots by design), a local fake model server and a
# wav played as the remote speaker. Writes PNGs to -OutDir: pill-listening, card-answer, card-thinking, card-error, settings-first-run.
param([string]$Exe = "$PSScriptRoot\..\src-tauri\target\debug\cue.exe", [string]$OutDir = "$env:TEMP\cue-shots")
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null
$Exe = (Resolve-Path $Exe).Path
$sidecarDir = (Resolve-Path (Join-Path $PSScriptRoot '..\ml-sidecar')).Path
$py = Join-Path $sidecarDir '.venv\Scripts\python.exe'
$wav = (& $py -c "import os,moonshine_voice as m;print(os.path.join(os.path.dirname(m.__file__),'assets','two_cities.wav'))")
$log = Join-Path $OutDir 'cue.log'
$cfgDir = Join-Path $OutDir 'config'; New-Item -ItemType Directory -Force $cfgDir | Out-Null   # throwaway settings, never yours
Add-Type -ReferencedAssemblies System.Windows.Forms, System.Drawing -TypeDefinition @'
using System; using System.Drawing; using System.Runtime.InteropServices; using System.Windows.Forms;
public static class Shot {
  [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  public static void Init() { SetProcessDPIAware(); }
  public static void Chord(byte[] mods, byte key) {
    foreach (var m in mods) keybd_event(m, 0, 0, UIntPtr.Zero);
    keybd_event(key, 0, 0, UIntPtr.Zero); keybd_event(key, 0, 2, UIntPtr.Zero);
    foreach (var m in mods) keybd_event(m, 0, 2, UIntPtr.Zero);
  }
  public static void Save(string path) {
    var b = Screen.PrimaryScreen.Bounds; int w = Math.Min(1300, b.Width), x = b.X + (b.Width - w) / 2, h = Math.Min(900, b.Height);
    using (var bmp = new Bitmap(w, h)) { using (var g = Graphics.FromImage(bmp)) g.CopyFromScreen(x, b.Y, 0, 0, bmp.Size); bmp.Save(path, System.Drawing.Imaging.ImageFormat.Png); }
  }
}
'@
[Shot]::Init()
function Wait-Log($pattern, $sec = 30) { $end = (Get-Date).AddSeconds($sec); while ((Get-Date) -lt $end) { $t = Get-Content -Raw $log -ErrorAction SilentlyContinue; if ($t -match $pattern) { return $Matches }; Start-Sleep -Milliseconds 200 }; return $null }
$VK_CTRL = 0x11; $VK_SHIFT = 0x10; $VK_SPACE = 0x20
function Open-Card { [Shot]::Chord(@($VK_CTRL, $VK_SHIFT), $VK_SPACE); Start-Sleep -Milliseconds 1200 }

function Start-Fake($delay) {
  $env:FAKE_LLM_FIRST_DELAY = "$delay"
  $f = Start-Process -FilePath $py -ArgumentList @('tests\fake_llm.py') -WorkingDirectory $sidecarDir -PassThru -RedirectStandardOutput (Join-Path $OutDir 'fake.out') -WindowStyle Hidden
  Remove-Item Env:FAKE_LLM_FIRST_DELAY
  $port = $null
  foreach ($i in 1..50) { $t = Get-Content -Raw (Join-Path $OutDir 'fake.out') -ErrorAction SilentlyContinue; if ($t -match '"port":\s*(\d+)') { $port = $Matches[1]; break }; Start-Sleep -Milliseconds 100 }
  [pscustomobject]@{ Proc = $f; Port = $port }
}
function Start-Cue($baseUrl, $key) {
  Get-Process cue -ErrorAction SilentlyContinue | ForEach-Object { try { $_.Kill(); $_.WaitForExit(5000) | Out-Null } catch {} }  # may already be exiting
  Remove-Item $log -ErrorAction SilentlyContinue
  $env:CUE_CONFIG_DIR = $cfgDir; $env:CUE_UNPROTECTED = '1'; $env:CUE_AUDIO_FILE = $wav; $env:CUE_AUTOLISTEN = '1'; $env:CUE_AUDIO_CHANNEL = 'remote'; $env:CUE_AUTOASK = '1'; $env:CUE_LLM_BASE_URL = $baseUrl
  if ($key) { $env:CUE_API_KEY = $key }
  $c = Start-Process -FilePath $Exe -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $OutDir 'out.log') -WindowStyle Hidden
  Remove-Item Env:CUE_CONFIG_DIR, Env:CUE_UNPROTECTED, Env:CUE_AUDIO_FILE, Env:CUE_AUTOLISTEN, Env:CUE_AUDIO_CHANNEL, Env:CUE_AUTOASK, Env:CUE_LLM_BASE_URL -ErrorAction SilentlyContinue
  Remove-Item Env:CUE_API_KEY -ErrorAction SilentlyContinue
  $c
}

Write-Host 'step 1: answered'
# 1) answered: pill with the live line, then the card with the streamed answer
$fake = Start-Fake 0
try {
  $c = Start-Cue "http://127.0.0.1:$($fake.Port)/v1" 'sk-good'
  if (Wait-Log 'answer done' 120) {
    Start-Sleep -Milliseconds 500
    [Shot]::Save((Join-Path $OutDir 'pill-listening.png'))
    Open-Card; [Shot]::Save((Join-Path $OutDir 'card-answer.png'))
  } else { Write-Host 'no answer arrived' }
  $c.Kill()
} finally { $fake.Proc.Kill() }

Write-Host 'step 2: thinking'
# 2) thinking: the model takes 25 s to start answering
$fake = Start-Fake 25
try {
  $c = Start-Cue "http://127.0.0.1:$($fake.Port)/v1" 'sk-good'
  if (Wait-Log 'audio listening' 120) {
    Start-Sleep -Seconds 9   # the first finished line arrives about 6 s into the clip
    Open-Card; [Shot]::Save((Join-Path $OutDir 'card-thinking.png'))
  }
  $c.Kill()
} finally { $fake.Proc.Kill() }

Write-Host 'step 3: error'
# 3) error: unreachable service
$c = Start-Cue 'https://cue-test.invalid/v1' 'sk-good'
try {
  if (Wait-Log 'answer error text' 120) { Open-Card; [Shot]::Save((Join-Path $OutDir 'card-error.png')) }
} finally { $c.Kill() }
Write-Host 'step 4: first run'
# 4) first run: the settings panel opens by itself (no key yet); then a second shot with Advanced visible is left to the checks
Get-Process cue -ErrorAction SilentlyContinue | ForEach-Object { try { $_.Kill(); $_.WaitForExit(5000) | Out-Null } catch {} }
$env:CUE_CONFIG_DIR = $cfgDir; $env:CUE_UNPROTECTED = '1'; $env:CUE_FIRST_RUN_PANEL = '1'
$c = Start-Process -FilePath $Exe -PassThru -WindowStyle Hidden
Remove-Item Env:CUE_CONFIG_DIR, Env:CUE_UNPROTECTED, Env:CUE_FIRST_RUN_PANEL
try { Start-Sleep -Seconds 6; [Shot]::Save((Join-Path $OutDir 'settings-first-run.png')) } finally { $c.Kill() }
Get-ChildItem $OutDir -Filter *.png | ForEach-Object { Write-Host $_.FullName }
