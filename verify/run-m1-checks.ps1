# M1 automated checks. Run with:  powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\run-m1-checks.ps1
# Requires the app (cue.exe from `pnpm tauri dev`) to be running. Drives the REAL global hotkeys and reads window
# state through Win32 (no control port). Safety: all clicks/keys go to our own topmost test windows; clicks are
# skipped unless the window under the cursor is the intended one. Your clipboard text is saved and restored.
param([string]$OutDir = "$env:TEMP\cue-m1")
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null

Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class W {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll", EntryPoint="GetWindowLongPtrW")] static extern IntPtr GetWindowLongPtr(IntPtr h, int i);
  [DllImport("user32.dll")] static extern bool GetWindowDisplayAffinity(IntPtr h, out uint a);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] public static extern bool RegisterHotKey(IntPtr h, int id, uint mod, uint vk);
  [DllImport("user32.dll")] public static extern bool UnregisterHotKey(IntPtr h, int id);
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern void mouse_event(uint f, int dx, int dy, uint d, UIntPtr e);
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint f);

  public static List<IntPtr> Visible() { var l = new List<IntPtr>();
    EnumWindows((h, _) => { if (IsWindowVisible(h)) l.Add(h); return true; }, IntPtr.Zero); return l; }  // top-to-bottom z-order
  public static string Title(IntPtr h) { var sb = new StringBuilder(256); GetWindowText(h, sb, 256); return sb.ToString(); }
  public static IntPtr[] FindAll(string title, uint pid) { var r = new List<IntPtr>();
    foreach (var h in Visible()) { uint p; GetWindowThreadProcessId(h, out p); if (p == pid && Title(h) == title) r.Add(h); } return r.ToArray(); }
  public static int Z(IntPtr h) { return Visible().IndexOf(h); }
  public static int[] Rect(IntPtr h) { RECT r; GetWindowRect(h, out r); return new[] { r.L, r.T, r.R - r.L, r.B - r.T }; }
  public static uint Ex(IntPtr h) { return (uint)GetWindowLongPtr(h, -20).ToInt64(); }
  public static uint Affinity(IntPtr h) { uint a; GetWindowDisplayAffinity(h, out a); return a; }

  public static void Chord(byte[] mods, byte key, bool ext) {
    foreach (var m in mods) keybd_event(m, 0, 0, UIntPtr.Zero);
    keybd_event(key, 0, ext ? 1u : 0u, UIntPtr.Zero); keybd_event(key, 0, (ext ? 1u : 0u) | 2u, UIntPtr.Zero);
    for (int i = mods.Length - 1; i >= 0; i--) keybd_event(mods[i], 0, 2, UIntPtr.Zero); }
  public static string RootTitleAt(int x, int y) { return Title(GetAncestor(WindowFromPoint(new POINT { X = x, Y = y }), 2)); }
  public static void ClickAt(int x, int y) { SetCursorPos(x, y); System.Threading.Thread.Sleep(80);
    mouse_event(2, 0, 0, 0, UIntPtr.Zero); mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
  public static bool SafeClick(int x, int y, string title) { if (RootTitleAt(x, y) != title) return false; ClickAt(x, y); return true; }
}
'@
[void][W]::SetProcessDpiAwarenessContext([IntPtr]-4)
Add-Type -AssemblyName System.Windows.Forms

$results = [ordered]@{}
function Rec($k, $pass, $detail) { $results[$k] = [pscustomobject]@{ Check = $k; Pass = [bool]$pass; Detail = $detail } }
function Pump($ms) { $t = [Diagnostics.Stopwatch]::StartNew(); while ($t.ElapsedMilliseconds -lt $ms) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 20 } }
function Near($a, $b, $tol = 3) { [math]::Abs($a - $b) -le $tol }

$NOACT = 0x08000000; $TOPM = 0x8; $TOOL = 0x80; $TRANSP = 0x20
$CTRL = 0x11; $SHIFT = 0x10; $ALT = 0x12

$proc = Get-Process cue -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $proc) { throw 'cue.exe is not running. Start it with `pnpm tauri dev` first (hotkeys would otherwise hit other apps).' }
$hud = [W]::FindAll('Cue', [uint32]$proc.Id) | Select-Object -First 1
if (-not $hud) { throw 'HUD window not found.' }
$scale = [W]::GetDpiForWindow($hud) / 96.0
$screenW = [W]::GetSystemMetrics(0)

# --- test windows (topmost, ours only) ---
$cnt = [hashtable]::Synchronized(@{ dA = 0; dB = 0; uA = 0; uB = 0 })   # d* = deactivations, u* = mouse-downs
function New-TestForm($x, $y, $w, $h, $title, $key) {
    $f = New-Object System.Windows.Forms.Form
    $f.StartPosition = 'Manual'; $f.Text = $title; $f.FormBorderStyle = 'None'; $f.ShowInTaskbar = $false
    $f.Location = New-Object System.Drawing.Point($x, $y); $f.Size = New-Object System.Drawing.Size($w, $h)
    $f.BackColor = [System.Drawing.Color]::DimGray; $f.TopMost = $true
    $c = $cnt   # closures capture local variables only, so hand them a local reference
    $f.Add_Deactivate({ $c["d$key"]++ }.GetNewClosure()); $f.Add_MouseDown({ $c["u$key"]++ }.GetNewClosure())
    $f.Show(); [System.Windows.Forms.Application]::DoEvents(); $f
}
$saveClip = $null; try { $saveClip = [System.Windows.Forms.Clipboard]::GetText() } catch {}

try {
    $B = New-TestForm ([int](($screenW - 500) / 2)) 0 500 400 'TestB' 'B'   # sits under the pill / card area
    $A = New-TestForm 1400 600 300 200 'TestA' 'A'
    Pump 600
    [void][W]::SafeClick(1550, 700, 'TestA'); Pump 400
    $aFocused = ([W]::GetForegroundWindow() -eq $A.Handle)

    # 1. pill geometry + flags (read-only default)
    $r = [W]::Rect($hud); $ex = [W]::Ex($hud)
    $okGeo = (Near $r[2] (400 * $scale)) -and (Near $r[3] (44 * $scale)) -and (Near ($r[0] + $r[2] / 2) ($screenW / 2)) -and (Near $r[1] (12 * $scale))
    Rec 'pill-geometry' $okGeo "rect=$($r -join ',') scale=$scale (want ~$([int](400*$scale))x$([int](44*$scale)), top-center)"
    $okFlags = (($ex -band $NOACT) -ne 0) -and (($ex -band $TOPM) -ne 0) -and (($ex -band $TOOL) -ne 0) -and (($ex -band $TRANSP) -ne 0) -and ([W]::Affinity($hud) -eq 0x11)
    Rec 'pill-flags-readonly-click-through-protected' $okFlags ("ex=0x{0:X} affinity=0x{1:X}" -f $ex, [W]::Affinity($hud))

    # 2. click-through (valid: HUD forced above TestB first, z-order asserted, then click lands on TestB)
    [W]::Chord(@($CTRL, $SHIFT), 0x20, $false); Pump 500       # expand (raises HUD)
    [W]::Chord(@($CTRL, $SHIFT), 0x20, $false); Pump 500       # collapse
    $zHud = [W]::Z($hud); $zB = [W]::Z($B.Handle)
    $cx = [int]($r[0] + $r[2] / 2); $cy = [int]($r[1] + $r[3] / 2)
    $inB = ($cx -ge $B.Left) -and ($cx -le $B.Right) -and ($cy -ge $B.Top) -and ($cy -le $B.Bottom)
    $before = $cnt['uB']
    if ($inB -and $zHud -lt $zB) { [W]::ClickAt($cx, $cy); Pump 500 }
    Rec 'pill-click-through' ($inB -and ($zHud -lt $zB) -and ($cnt['uB'] -gt $before)) "HUD above B (z $zHud < $zB)=$($zHud -lt $zB); click point inside B=$inB; B received click=$($cnt['uB'] -gt $before)"
    [void][W]::SafeClick(1550, 700, 'TestA'); Pump 400

    # 3. card opens/closes with the hotkey, never takes focus
    $cnt['dA'] = 0
    [W]::Chord(@($CTRL, $SHIFT), 0x20, $false); Pump 700
    $r2 = [W]::Rect($hud); $ex2 = [W]::Ex($hud)
    $okCard = (Near $r2[2] (480 * $scale)) -and ($r2[3] -gt $r[3] + 10) -and ($r2[3] -le (340 * $scale + 3)) -and (($ex2 -band $NOACT) -ne 0)
    Rec 'card-open-geometry' $okCard "rect=$($r2 -join ',') (want ~$([int](480*$scale)) wide, taller than pill, <= $([int](340*$scale)) tall, still no-activate)"
    Rec 'card-open-does-not-steal-focus' (([W]::GetForegroundWindow() -eq $A.Handle) -and ($cnt['dA'] -eq 0)) "TestA still foreground=$([W]::GetForegroundWindow() -eq $A.Handle); TestA deactivations=$($cnt['dA'])"

    # 4. dynamic hotkeys: claimed only while the card is open (RegisterHotKey fails when someone else holds it)
    $freeWhileOpenUp = [W]::RegisterHotKey([IntPtr]::Zero, 9001, 0x4003, 0x26)    # Ctrl+Alt+Up
    $freeWhileOpenCopy = [W]::RegisterHotKey([IntPtr]::Zero, 9002, 0x4006, 0x43)  # Ctrl+Shift+C
    if ($freeWhileOpenUp) { [void][W]::UnregisterHotKey([IntPtr]::Zero, 9001) }
    if ($freeWhileOpenCopy) { [void][W]::UnregisterHotKey([IntPtr]::Zero, 9002) }

    # 5. copy code
    [System.Windows.Forms.Clipboard]::SetText('sentinel-before-copy')
    [W]::Chord(@($CTRL, $SHIFT), 0x43, $false); Pump 600
    $clip = [System.Windows.Forms.Clipboard]::GetText()
    Rec 'copy-code-hotkey' ($clip -like 'def shard*') "clipboard starts with: '$($clip.Substring(0, [math]::Min(24, $clip.Length)))'"

    # collapse, then the dynamic chords must be free again
    [W]::Chord(@($CTRL, $SHIFT), 0x20, $false); Pump 600
    $freeAfterUp = [W]::RegisterHotKey([IntPtr]::Zero, 9003, 0x4003, 0x26)
    $freeAfterCopy = [W]::RegisterHotKey([IntPtr]::Zero, 9004, 0x4006, 0x43)
    if ($freeAfterUp) { [void][W]::UnregisterHotKey([IntPtr]::Zero, 9003) }
    if ($freeAfterCopy) { [void][W]::UnregisterHotKey([IntPtr]::Zero, 9004) }
    Rec 'card-hotkeys-claimed-only-while-open' ((-not $freeWhileOpenUp) -and (-not $freeWhileOpenCopy) -and $freeAfterUp -and $freeAfterCopy) "free while open: scroll=$freeWhileOpenUp copy=$freeWhileOpenCopy (want False); free after collapse: scroll=$freeAfterUp copy=$freeAfterCopy (want True)"

    # 6. Quick Type round trip
    $cnt['dA'] = 0
    [W]::Chord(@($CTRL, $SHIFT), 0x4B, $false); Pump 900
    $fgHud = ([W]::GetForegroundWindow() -eq $hud); $exQ = [W]::Ex($hud)
    Rec 'quicktype-takes-focus-and-is-interactive' ($fgHud -and (($exQ -band $NOACT) -eq 0) -and (($exQ -band $TRANSP) -eq 0) -and ([W]::Affinity($hud) -eq 0x11)) ("HUD foreground=$fgHud; ex=0x{0:X}; affinity=0x{1:X} (still protected)" -f $exQ, [W]::Affinity($hud))
    [System.Windows.Forms.SendKeys]::SendWait('hello cue{ENTER}'); Pump 900
    $exAfter = [W]::Ex($hud); $rq = [W]::Rect($hud)
    $restored = ([W]::GetForegroundWindow() -eq $A.Handle)
    Rec 'quicktype-enter-restores-focus-and-readonly' ($restored -and (($exAfter -band $NOACT) -ne 0) -and (($exAfter -band $TRANSP) -ne 0) -and ([W]::Affinity($hud) -eq 0x11) -and (Near $rq[2] (480 * $scale))) ("previous window foreground again=$restored; ex=0x{0:X}; card width={1}; blur seen by TestA during quick type (expected)={2}" -f $exAfter, $rq[2], ($cnt['dA'] -gt 0))
    [W]::Chord(@($CTRL, $SHIFT), 0x20, $false); Pump 500   # collapse

    # 7. Quick Type Esc cancels and restores focus
    [W]::Chord(@($CTRL, $SHIFT), 0x4B, $false); Pump 900
    [System.Windows.Forms.SendKeys]::SendWait('{ESC}'); Pump 700
    Rec 'quicktype-esc-cancels' (([W]::GetForegroundWindow() -eq $A.Handle) -and ((([W]::Ex($hud)) -band $NOACT) -ne 0)) "previous window foreground=$([W]::GetForegroundWindow() -eq $A.Handle)"

    # 8. Tutor mode: canvas created lazily, protected, click-through (canvas forced above TestB, z-order asserted)
    [W]::Chord(@($CTRL, $SHIFT), 0x54, $false); Pump 3500
    $cv = [W]::FindAll('Cue Canvas', [uint32]$proc.Id)
    if ($cv.Count -ge 1) {
        $c0 = $cv[0]; $exC = [W]::Ex($c0); $zC = [W]::Z($c0); $zB2 = [W]::Z($B.Handle)
        $px = [int]($B.Left + 50); $py = [int]($B.Top + 50)
        $b4 = $cnt['uB']; if ($zC -lt $zB2) { [W]::ClickAt($px, $py); Pump 500 }
        Rec 'tutor-canvas-protected-and-click-through' (([W]::Affinity($c0) -eq 0x11) -and (($exC -band $NOACT) -ne 0) -and ($zC -lt $zB2) -and ($cnt['uB'] -gt $b4)) ("affinity=0x{0:X}; canvas above B (z $zC < $zB2)=$($zC -lt $zB2); B received click=$($cnt['uB'] -gt $b4)" -f [W]::Affinity($c0))
    } else { Rec 'tutor-canvas-protected-and-click-through' $false 'canvas window not found' }
    [W]::Chord(@($CTRL, $SHIFT), 0x54, $false); Pump 1500
    Rec 'tutor-canvas-destroyed-on-copilot' (([W]::FindAll('Cue Canvas', [uint32]$proc.Id)).Count -eq 0) 'canvas gone after switching back'
}
finally {
    if ($A) { $A.Close() }; if ($B) { $B.Close() }
    try { if ($null -ne $saveClip -and $saveClip -ne '') { [System.Windows.Forms.Clipboard]::SetText($saveClip) } else { [System.Windows.Forms.Clipboard]::Clear() } } catch {}
}

$results.Values | Format-Table -AutoSize -Wrap | Out-String -Width 220
$results.Values | ConvertTo-Json | Set-Content "$OutDir\results.json"
if (($results.Values | Where-Object { -not $_.Pass }).Count -gt 0) { exit 1 }
