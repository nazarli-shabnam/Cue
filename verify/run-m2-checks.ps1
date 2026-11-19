# M2 automated checks. Run with:  powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\run-m2-checks.ps1
# Needs a debug build with embedded assets:  pnpm exec vite build; cd src-tauri; cargo build --features tauri/custom-protocol
# Starts cue.exe itself (CUE_TUTORIAL), drives it with synthetic mouse/keyboard input against a topmost WinForms
# fixture, and reads progress from cue's debug log ("[cue] step i/n", "[cue] hook->emit N us").
# Safety: every click is skipped unless the window under the cursor is the intended test window.
param([string]$Exe = "$PSScriptRoot\..\src-tauri\target\debug\cue.exe", [string]$OutDir = "$env:TEMP\cue-m2", [switch]$Notepad)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null
$Exe = (Resolve-Path $Exe).Path

Add-Type -ReferencedAssemblies System.Windows.Forms, System.Drawing -TypeDefinition @'
using System; using System.Drawing; using System.Runtime.InteropServices; using System.Text; using System.Windows.Forms;
public class Fixture : Form {
  public int Downs, F7s;
  public Fixture(string title, int x, int y, int w, int h) {
    Text = title; StartPosition = FormStartPosition.Manual; Location = new Point(x, y); Size = new Size(w, h);
    TopMost = true; KeyPreview = true; ShowInTaskbar = false; BackColor = Color.White;
    MouseDown += (s, e) => Downs++;
    KeyDown += (s, e) => { if (e.KeyCode == Keys.F7) F7s++; };
  }
}
public static class W {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern void mouse_event(uint f, int dx, int dy, uint d, UIntPtr e);
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint f);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool GetWindowDisplayAffinity(IntPtr h, out uint a);
  // Display affinity of every top-level window with this title owned by this process id (0x11 = excluded from capture).
  public static uint[] Affinities(string title, uint pid) { var l = new System.Collections.Generic.List<uint>();
    EnumWindows((h, _) => { uint p; GetWindowThreadProcessId(h, out p); var sb = new StringBuilder(256); GetWindowText(h, sb, 256);
      if (p == pid && sb.ToString() == title) { uint a; GetWindowDisplayAffinity(h, out a); l.Add(a); } return true; }, IntPtr.Zero);
    return l.ToArray(); }
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out RECT r, int sz);
  public static int[] Frame(IntPtr h) { RECT r; DwmGetWindowAttribute(h, 9, out r, 16); return new[] { r.L, r.T, r.R - r.L, r.B - r.T }; }
  public static string RootTitleAt(int x, int y) { var sb = new StringBuilder(256);
    GetWindowText(GetAncestor(WindowFromPoint(new POINT { X = x, Y = y }), 2), sb, 256); return sb.ToString(); }
  public static void Move(int x, int y) { SetCursorPos(x, y); }
  public static void Btn(uint flags) { mouse_event(flags, 0, 0, 0, UIntPtr.Zero); }
  public static void Key(byte[] mods, byte key) {
    foreach (var m in mods) keybd_event(m, 0, 0, UIntPtr.Zero);
    keybd_event(key, 0, 0, UIntPtr.Zero); keybd_event(key, 0, 2, UIntPtr.Zero);
    for (int i = mods.Length - 1; i >= 0; i--) keybd_event(mods[i], 0, 2, UIntPtr.Zero); }
}
'@
[void][W]::SetProcessDpiAwarenessContext([IntPtr]-4)
Add-Type -AssemblyName System.Windows.Forms

$results = [ordered]@{}
function Rec($k, $pass, $detail) { $results[$k] = [pscustomobject]@{ Check = $k; Pass = [bool]$pass; Detail = $detail } }
function Pump($ms) { $t = [Diagnostics.Stopwatch]::StartNew(); while ($t.ElapsedMilliseconds -lt $ms) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 15 } }
$CTRL = [byte]0x11; $SHIFT = [byte]0x10; $F7 = [byte]0x76

$title = "CueFixture"; $Total = 20
$fx = New-Object Fixture -ArgumentList $title, 200, 100, 1000, 700
$fx.Show(); Pump 400
[void][W]::SetForegroundWindow($fx.Handle); Pump 200
$script:clicksAtFixture = 0; $script:f7Sent = 0
Write-Host ("Display scale for the fixture: {0}%" -f [int]([W]::GetDpiForWindow($fx.Handle) / 96.0 * 100))

function Frame { $f = [W]::Frame($fx.Handle); $d = [W]::GetDpiForWindow($fx.Handle); [pscustomobject]@{ X=$f[0]; Y=$f[1]; W=$f[2]; H=$f[3]; Scale=$d/96.0 } }
# Click-step i has a box at a DIP offset from the frame's top-left; Center returns its center in physical px.
function Box($i) { $k = [math]::Floor($i / 2); [pscustomobject]@{ X = 30 + ($k % 4) * 110; Y = 90 + [math]::Floor($k / 4) * 70; W = 90; H = 40 } }
function Center($i) { $f = Frame; $b = Box $i; @([int]($f.X + ($b.X + $b.W / 2) * $f.Scale), [int]($f.Y + ($b.Y + $b.H / 2) * $f.Scale)) }
function ClickAt($x, $y, $button = 'left', $expect = $title) {
  if ([W]::RootTitleAt($x, $y) -notlike $expect) { return $false }
  [W]::Move($x, $y); Pump 60
  if ($button -eq 'right') { [W]::Btn(8); [W]::Btn(16) } else { [W]::Btn(2); [W]::Btn(4) }
  $script:clicksAtFixture++
  Pump 120; $true
}

# 20 mixed steps: even index = click on its box, odd index = Ctrl+F7.
$steps = for ($i = 0; $i -lt $Total; $i++) {
  if ($i % 2 -eq 0) { $b = Box $i
    @{ instruction = "Click box $($i/2+1)"; target = @{ window = @{ title = $title }; rect = @($b.X, $b.Y, $b.W, $b.H) }; expect = @{ kind = 'click'; button = 'left' } } }
  else { @{ instruction = "Press Ctrl+F7"; expect = @{ kind = 'hotkey'; keys = 'Ctrl+F7' } } }
}
$tut = Join-Path $OutDir 'fixture-tutorial.json'
@{ version = 1; title = 'Fixture'; steps = @($steps) } | ConvertTo-Json -Depth 8 | Set-Content $tut -Encoding utf8

function Start-Cue($tag, $file = $tut) {
  $log = Join-Path $OutDir "cue-$tag.log"; Remove-Item $log -ErrorAction SilentlyContinue
  $env:CUE_TUTORIAL = $file
  $p = Start-Process $Exe -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $OutDir "cue-$tag.out")
  Remove-Item Env:CUE_TUTORIAL
  [pscustomobject]@{ Proc = $p; Log = $log }
}
function LogText($c) { try { $fs = [IO.File]::Open($c.Log, 'Open', 'Read', 'ReadWrite'); (New-Object IO.StreamReader $fs).ReadToEnd() } catch { '' } }
function WaitStep($c, $n, $ms = 3000, $of = $Total) {
  $t = [Diagnostics.Stopwatch]::StartNew()
  while ($t.ElapsedMilliseconds -lt $ms) { if ((LogText $c) -match "\[cue\] step $n/$of") { return $true }; Pump 50 }
  $false
}
function NoAdvance($c, $n, $ms = 700) { Pump $ms; -not ((LogText $c) -match "\[cue\] step $n/$Total") }
function PressF7($mods) { [void][W]::SetForegroundWindow($fx.Handle); Pump 100; $script:f7Sent++; [W]::Key($mods, $F7); Pump 150 }

$cue = Start-Cue 'main'
try {
  Rec 'start: step 1 shown' (WaitStep $cue 1 25000) "log $($cue.Log)"
  [void][W]::SetForegroundWindow($fx.Handle); Pump 200
  $aff = [W]::Affinities('Cue Canvas', [uint32]$cue.Proc.Id)
  Rec 'canvas excluded from capture' ($aff.Count -gt 0 -and -not ($aff | Where-Object { $_ -ne 0x11 })) "affinities: $($aff -join ',')"

  # ---- negatives on step 1 (click) ----
  $c = Center 0; $f = Frame
  $outX = $f.X + 20; $outY = $f.Y + $f.H - 30
  [void](ClickAt $outX $outY)
  Rec 'neg: click outside ring' (NoAdvance $cue 2) ''
  [void](ClickAt $c[0] $c[1] 'right')
  Rec 'neg: wrong button' (NoAdvance $cue 2) ''
  if ([W]::RootTitleAt($c[0], $c[1]) -eq $title) {  # down inside, up outside
    [W]::Move($c[0], $c[1]); Pump 60; [W]::Btn(2); Pump 40; [W]::Move($outX, $outY); Pump 40; [W]::Btn(4); $script:clicksAtFixture++; Pump 150
  }
  Rec 'neg: down inside, up outside' (NoAdvance $cue 2) ''
  $cover = New-Object System.Windows.Forms.Form
  $cover.Text = 'CueCover'; $cover.StartPosition = 'Manual'; $cover.Location = New-Object Drawing.Point ($c[0] - 100), ($c[1] - 60)
  $cover.Size = New-Object Drawing.Size 200, 120; $cover.TopMost = $true; $cover.ShowInTaskbar = $false; $cover.Show(); Pump 300
  if ([W]::RootTitleAt($c[0], $c[1]) -eq 'CueCover') { [W]::Move($c[0], $c[1]); Pump 60; [W]::Btn(2); [W]::Btn(4); Pump 150 }
  Rec 'neg: covering window' (NoAdvance $cue 2) ''
  $cover.Close(); Pump 300
  [void][W]::SetForegroundWindow($fx.Handle); Pump 200

  # ---- step 1 positive, then hotkey negatives ----
  $ok = (ClickAt $c[0] $c[1]) -and (WaitStep $cue 2)
  Rec 'click step advances' $ok ''
  PressF7 @($CTRL, $SHIFT)
  Rec 'neg: wrong modifiers on hotkey' (NoAdvance $cue 3) ''
  PressF7 @($CTRL)
  Rec 'hotkey step advances' (WaitStep $cue 3) ''

  # ---- move the window, then click the re-resolved target (step 3 = index 2) ----
  $fx.Location = New-Object Drawing.Point ($fx.Location.X + 70), ($fx.Location.Y + 50); Pump 900
  $c = Center 2
  Rec 'moved window: click verifies' ((ClickAt $c[0] $c[1]) -and (WaitStep $cue 4)) ''

  # ---- finish the remaining steps (index 3..19 => steps 4..20) ----
  for ($i = 3; $i -lt $Total; $i++) {
    if ($i -eq 4) {  # click step: hide the target window, the session must wait, then resume when it returns
      $fx.Hide(); Pump 1300
      $waited = (LogText $cue) -match '\[cue\] waiting for'
      $fx.Show(); [void][W]::SetForegroundWindow($fx.Handle); Pump 1300
      Rec 'hidden target: waits, then resumes' ($waited -and ((LogText $cue) -match '\[cue\] resumed')) ''
    }
    if ($i % 2 -eq 1) { PressF7 @($CTRL) } else { $c = Center $i; [void](ClickAt $c[0] $c[1]) }
    Pump 150
  }
  Pump 800
  $log = LogText $cue
  Rec '20 steps complete in order' (($log -match 'tutorial stopped') -and ($log -match "\[cue\] step $Total/$Total")) ''
  $lat = @([regex]::Matches($log, 'hook->emit (\d+) us') | ForEach-Object { [int]$_.Groups[1].Value } | Sort-Object)
  if ($lat.Count) { $p95 = $lat[[math]::Min($lat.Count - 1, [int][math]::Ceiling($lat.Count * 0.95) - 1)]; Rec 'latency p95 < 10 ms' ($p95 -lt 10000) "p95=$p95 us over $($lat.Count) verifications" }
  else { Rec 'latency p95 < 10 ms' $false 'no samples' }
  if ($log -match 'slowest hook callback (\d+) us') { Rec 'hook callback max < 1 ms' ([int]$Matches[1] -lt 1000) "max=$($Matches[1]) us" }
  else { Rec 'hook callback max < 1 ms' $false 'no sample' }
  $on = ([regex]::Matches($log, 'keyboard hook on')).Count; $off = ([regex]::Matches($log, 'keyboard hook off')).Count
  Rec 'keyboard hook only on hotkey steps' (($on -eq $Total / 2) -and ($off -eq $Total / 2 - 1)) "on=$on off=$off (10 hotkey steps; the last ends the session)"
  Rec 'no swallowing: mouse downs' ($fx.Downs -eq $script:clicksAtFixture) "fixture $($fx.Downs) / sent $($script:clicksAtFixture)"
  Rec 'no swallowing: key downs' ($fx.F7s -eq $script:f7Sent) "fixture $($fx.F7s) / sent $($script:f7Sent)"
} finally { if (-not $cue.Proc.HasExited) { $cue.Proc.Kill() } }

# ---- cleanup: kill cue mid-step, input must stay normal ----
$cue2 = Start-Cue 'kill'
try {
  $started = WaitStep $cue2 1 25000
  $cue2.Proc.Kill(); $cue2.Proc.WaitForExit(3000) | Out-Null; Pump 500
  $before = $fx.Downs; $c = Center 0
  [void](ClickAt $c[0] $c[1])
  Rec 'cleanup: kill mid-step leaves input working' ($started -and ($fx.Downs -eq $before + 1)) "downs $before -> $($fx.Downs)"
} finally { if (-not $cue2.Proc.HasExited) { $cue2.Proc.Kill() } }
$fx.Close()  # the topmost fixture would cover Notepad

# ---- optional: real Notepad end to end (File menu from UI Automation, one click step) ----
if ($Notepad -and (Get-Process notepad -ErrorAction SilentlyContinue)) {
  Write-Host "Skipping the Notepad check: Notepad is already running (close it first so nothing of yours is touched)."
} elseif ($Notepad) {
  Start-Process notepad.exe; Pump 3500
  $gen = Join-Path $OutDir 'notepad-tutorial.json'
  & powershell -STA -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\make-tutorial.ps1" -Exe notepad.exe -Elements File -Out $gen | Out-Null
  $cue3 = Start-Cue 'notepad' $gen
  try {
    $started = WaitStep $cue3 1 25000 1
    $npProc = Get-Process notepad | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
    [void][W]::SetForegroundWindow($npProc.MainWindowHandle); Pump 600
    $f = [W]::Frame($npProc.MainWindowHandle); $scale = [W]::GetDpiForWindow($npProc.MainWindowHandle) / 96.0
    $r = (Get-Content $gen -Raw | ConvertFrom-Json).steps[0].target.rect
    $x = [int]($f[0] + ($r[0] + $r[2] / 2) * $scale); $y = [int]($f[1] + ($r[1] + $r[3] / 2) * $scale)
    $clicked = ClickAt $x $y 'left' '*Notepad*'
    Pump 800
    if (-not $clicked) { Write-Host "SKIPPED real Notepad click: Notepad was not the window under the point (focus rules); rerun with nothing covering it." }
    else {
    Rec 'real Notepad: File click completes tutorial' ($started -and $clicked -and ((LogText $cue3) -match 'tutorial stopped')) "started=$started clicked=$clicked at=($x,$y) under=[$([W]::RootTitleAt($x, $y))] frame=$($f -join ',') scale=$scale"
    }
  } finally {
    if (-not $cue3.Proc.HasExited) { $cue3.Proc.Kill() }
    # only the instance this check started exists here; close it politely (a prompt would mean unsaved text, never force-kill)
    Get-Process notepad -ErrorAction SilentlyContinue | ForEach-Object { [void]$_.CloseMainWindow() }
  }
}

$results.Values | Format-Table -AutoSize | Out-String | Write-Host
$fail = @($results.Values | Where-Object { -not $_.Pass }).Count
Write-Host ("{0} checks, {1} failed" -f $results.Count, $fail)
Write-Host "Not automated: Meet / Win+Shift+S invisibility (the canvas capture-exclusion flag is checked above)."
exit $fail
