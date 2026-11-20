# M5.5 checks: the HUD buttons and the settings panel, driven with real mouse clicks. Run with:
#   powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\run-m55-checks.ps1
# Needs the embedded debug build (pnpm exec vite build; cd src-tauri; cargo build --features tauri/custom-protocol) and the sidecar venv.
# Buttons are found through UI Automation (their aria-labels), so the checks do not depend on pixel layout. A topmost WinForms
# fixture plays "the user's app": it must stay the foreground window while HUD buttons are clicked and keep receiving keys.
# Uses a throwaway config folder (CUE_CONFIG_DIR) and a FAKE key; if a real credential Cue/llm-api-key exists it stops without
# touching it. Writes nothing to your settings.json.
param([string]$Exe = "$PSScriptRoot\..\src-tauri\target\debug\cue.exe", [string]$OutDir = "$env:TEMP\cue-m55")
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null
$Exe = (Resolve-Path $Exe).Path
$py = (Resolve-Path (Join-Path $PSScriptRoot '..\ml-sidecar\.venv\Scripts\python.exe')).Path
$target = 'Cue/llm-api-key'
function HasCred { -not ((cmdkey /list:$target 2>&1 | Out-String) -match 'NONE') }
if (HasCred) { Write-Host "A credential named $target already exists (a real key?). Not touching it; remove it first to run this check."; exit 2 }

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
Add-Type -ReferencedAssemblies System.Windows.Forms, System.Drawing -TypeDefinition @'
using System; using System.Drawing; using System.Runtime.InteropServices; using System.Text; using System.Windows.Forms;
public class FocusFixture : Form {
  public int F8Count;
  public FocusFixture() {
    Text = "CueFocusFixture"; StartPosition = FormStartPosition.Manual; Location = new Point(200, 420); Size = new Size(420, 160);
    TopMost = true; KeyPreview = true; ShowInTaskbar = false; BackColor = Color.White;
    KeyDown += (s, e) => { if (e.KeyCode == Keys.F8) F8Count++; };
  }
}
public static class Native {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int dx, int dy, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern bool GetWindowDisplayAffinity(IntPtr h, out uint a);
  public static uint Affinity(IntPtr h) { uint a; GetWindowDisplayAffinity(h, out a); return a; }
  public static void Click(int x, int y) { SetCursorPos(x - 4, y); System.Threading.Thread.Sleep(100); SetCursorPos(x, y); System.Threading.Thread.Sleep(150); mouse_event(2, 0, 0, 0, UIntPtr.Zero); mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
}
'@
[Native]::SetProcessDPIAware() | Out-Null

$results = @()
function Check($name, $ok, $detail = '') { $script:results += [pscustomobject]@{ Name = $name; Ok = [bool]$ok; Detail = $detail }; Write-Host ("{0,-4} {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail) }
function Stop-Cue { Get-Process cue -ErrorAction SilentlyContinue | ForEach-Object { try { $_.Kill(); $_.WaitForExit(5000) | Out-Null } catch {} } }
$AE = [System.Windows.Automation.AutomationElement]
function Hud-Window($procId) {
  $cond = New-Object System.Windows.Automation.PropertyCondition($AE::ProcessIdProperty, $procId)
  foreach ($w in $AE::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $cond)) { if ($w.Current.Name -eq 'Cue' -and $w.Current.BoundingRectangle.Width -gt 100) { return $w } }
}
function Find-Named($win, $name, [switch]$Like) {
  foreach ($e in $win.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) {
    $t = $e.Current.ControlType.ProgrammaticName
    if ($t -in 'ControlType.ToolTip', 'ControlType.Text', 'ControlType.Group', 'ControlType.Pane', 'ControlType.Image') { continue }   # hover tooltips repeat a button's name
    $n = $e.Current.Name
    if ($Like) { if ($n -like "*$name*") { return $e } } elseif ($n -eq $name) { return $e }
  }
}
function Wait-Element($procId, $name, $sec = 10, [switch]$Like) {
  $end = (Get-Date).AddSeconds($sec)
  while ((Get-Date) -lt $end) { $w = Hud-Window $procId; if ($w) { $e = Find-Named $w $name -Like:$Like; if ($e) { return $e } }; Start-Sleep -Milliseconds 250 }
}
function Wait-Gone($procId, $name, $sec = 10) {
  $end = (Get-Date).AddSeconds($sec)
  while ((Get-Date) -lt $end) { $w = Hud-Window $procId; if (-not $w -or -not (Find-Named $w $name)) { return $true }; Start-Sleep -Milliseconds 250 }
  $false
}
function Wait-HudForeground($procId, $sec = 5) {
  $end = (Get-Date).AddSeconds($sec)
  while ((Get-Date) -lt $end) { $w = Hud-Window $procId; if ($w -and [Native]::GetForegroundWindow() -eq [IntPtr]$w.Current.NativeWindowHandle) { return $true }; Start-Sleep -Milliseconds 150 }
  $false
}
function Click-Element($e) { Start-Sleep -Milliseconds 350; $r = $e.Current.BoundingRectangle;  # let the HUD finish moving/resizing first
  [Native]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)) }
function Wait-Log($log, $pattern, $sec = 30) { $end = (Get-Date).AddSeconds($sec); while ((Get-Date) -lt $end) { $t = Get-Content -Raw $log -ErrorAction SilentlyContinue; if ($t -match $pattern) { return $true }; Start-Sleep -Milliseconds 200 }; $false }

# a wav to play when Listen is clicked (low-level noise: no mic needed)
$noise = Join-Path $OutDir 'noise.wav'
& $py -c "import wave,sys,numpy as np;w=wave.open(sys.argv[1],'wb');w.setnchannels(1);w.setsampwidth(2);w.setframerate(16000);w.writeframes((np.random.randn(16000*120)*60).astype('<i2').tobytes());w.close()" $noise
$cfg = Join-Path $OutDir 'config'; Remove-Item -Recurse -Force $cfg -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force $cfg | Out-Null
$settingsFile = Join-Path $cfg 'settings.json'

$fixture = New-Object FocusFixture
$fixture.Show(); [System.Windows.Forms.Application]::DoEvents()
function Refocus-Fixture {
  # a tap on Alt lets SetForegroundWindow succeed from a background script
  foreach ($try in 1..10) {
    [Native]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero); [Native]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)
    [Native]::SetForegroundWindow($fixture.Handle) | Out-Null
    foreach ($i in 1..5) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 40 }
    if ([Native]::GetForegroundWindow() -eq $fixture.Handle) { return $true }
  }
  $false
}
function Fixture-Gets-Keys {
  $before = $fixture.F8Count
  [Native]::keybd_event(0x77, 0, 0, [UIntPtr]::Zero); [Native]::keybd_event(0x77, 0, 2, [UIntPtr]::Zero)   # F8
  foreach ($i in 1..10) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 40 }
  $fixture.F8Count -gt $before
}
function Start-Cue($log, $env) {
  Stop-Cue; Remove-Item $log -ErrorAction SilentlyContinue
  foreach ($k in $env.Keys) { Set-Item "Env:$k" $env[$k] }
  $c = Start-Process -FilePath $Exe -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $OutDir 'out.log') -WindowStyle Hidden
  foreach ($k in $env.Keys) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue }
  $c
}

try {
  # ---- round 1: buttons, focus, settings ----
  $log = Join-Path $OutDir 'cue1.log'
  $c = Start-Cue $log @{ CUE_CONFIG_DIR = $cfg; CUE_AUDIO_FILE = $noise; CUE_AUDIO_CHANNEL = 'remote' }
  $listenBtn = Wait-Element $c.Id 'Start listening' 30
  Check 'HUD buttons are exposed (UI Automation)' $listenBtn
  Check 'HUD stays capture-excluded (display affinity 0x11)' ((Hud-Window $c.Id) -and ([Native]::Affinity([IntPtr](Hud-Window $c.Id).Current.NativeWindowHandle) -eq 0x11))
  Start-Sleep -Seconds 2
  Check 'test fixture is the foreground window (precondition)' (Refocus-Fixture)
  $fg0 = [Native]::GetForegroundWindow()

  Click-Element $listenBtn
  Check 'clicking the dot starts listening' (Wait-Log $log 'audio listening' 90)
  Check 'a HUD click does not take focus from the user''s app' ([Native]::GetForegroundWindow() -eq $fg0)
  Check 'the user''s app still receives keystrokes after the click' (Fixture-Gets-Keys)
  $stopBtn = Wait-Element $c.Id 'Stop listening' 5
  Click-Element $stopBtn
  Check 'clicking the dot again stops listening' (Wait-Log $log 'audio stopped' 15)

  $chip = Wait-Element $c.Id 'Switch to Tutor' 5
  Click-Element $chip
  Check 'clicking the mode chip switches to Tutor' (Wait-Element $c.Id 'Switch to Copilot' 5)
  Click-Element (Wait-Element $c.Id 'Switch to Copilot' 5)
  Check 'and back to Copilot' (Wait-Element $c.Id 'Switch to Tutor' 5)

  Click-Element (Wait-Element $c.Id 'Show answer' 5)
  $hide = Wait-Element $c.Id 'Hide answer' 5
  Check 'the expand button opens the card' $hide
  if ($hide) { Click-Element $hide }
  Check 'the hide button collapses it' (Wait-Element $c.Id 'Show answer' 5)
  Check 'focus still with the user''s app after card buttons' ([Native]::GetForegroundWindow() -eq $fg0 -and (Fixture-Gets-Keys))

  # settings: open, no technical fields, pick a provider, type a key
  Click-Element (Wait-Element $c.Id 'Settings' 5)
  $prov = Wait-Element $c.Id 'AI provider' 10
  Check 'the settings button opens the panel' $prov
  $w = Hud-Window $c.Id
  Check 'no service address field for a standard provider' (-not (Find-Named $w 'Service address'))
  Check 'no model field until Advanced' (-not (Find-Named $w 'Model'))
  $adv = Find-Named $w 'Advanced' -Like
  Click-Element $adv; Start-Sleep -Milliseconds 400
  $w = Hud-Window $c.Id
  Check 'Advanced reveals model and (read-only) address' ((Find-Named $w 'Model') -and (Find-Named $w 'Service address'))
  Click-Element (Find-Named $w 'Advanced' -Like); Start-Sleep -Milliseconds 300

  Check 'the settings panel takes keyboard focus (it has a text box)' (Wait-HudForeground $c.Id 5)
  Click-Element (Wait-Element $c.Id 'AI provider' 5)
  Click-Element (Wait-Element $c.Id 'OpenRouter' 5)   # the provider list is drawn in the panel (a native dropdown would be a separate, capturable window)
  Start-Sleep -Milliseconds 800
  $saved = if (Test-Path $settingsFile) { Get-Content -Raw $settingsFile } else { '' }
  Check 'picking a provider saves it without typing an address' ($saved -match '"provider":\s*"openrouter"' -and $saved -match '"base_url":\s*""')
  $keyBox = Wait-Element $c.Id 'API key' 5
  $keyBox.SetFocus(); Start-Sleep -Milliseconds 500
  [System.Windows.Forms.SendKeys]::SendWait('sk-fake-settings-key-1234{ENTER}')
  Start-Sleep -Milliseconds 1200
  Check 'a typed key is stored in Credential Manager' (HasCred)
  Check 'the key is not written to settings.json' (-not ((Get-Content -Raw $settingsFile) -match 'sk-fake'))
  Check 'the panel never shows the stored key back' (-not (Find-Named (Hud-Window $c.Id) 'sk-fake' -Like))

  # custom reveals the address field
  Click-Element (Wait-Element $c.Id 'AI provider' 5)
  Click-Element (Wait-Element $c.Id 'Custom' 5)
  Start-Sleep -Milliseconds 600
  Check 'Custom reveals the service address field' (Wait-Element $c.Id 'Service address' 5)

  Click-Element (Wait-Element $c.Id 'Close settings' 5)
  Check 'the close button hides the panel' (Wait-Gone $c.Id 'AI provider' 5)
  Start-Sleep -Milliseconds 600
  Check 'focus returns to the user''s app after settings close' ([Native]::GetForegroundWindow() -eq $fg0 -or (Fixture-Gets-Keys))
  Stop-Cue
  cmdkey /delete:$target | Out-Null

  # ---- round 2: first run opens the panel by itself ----
  Remove-Item -Recurse -Force $cfg -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force $cfg | Out-Null
  $c = Start-Cue (Join-Path $OutDir 'cue2.log') @{ CUE_CONFIG_DIR = $cfg; CUE_FIRST_RUN_PANEL = '1' }
  Check 'first run without a key opens the settings panel' (Wait-Element $c.Id 'AI provider' 20)
  Stop-Cue
} finally {
  if (HasCred) { cmdkey /delete:$target | Out-Null }   # never leave the fake key behind
  Stop-Cue
  $fixture.Close()
}
$bad = @($results | Where-Object { -not $_.Ok }).Count
Write-Host "`n$($results.Count - $bad)/$($results.Count) passed"
exit $bad
