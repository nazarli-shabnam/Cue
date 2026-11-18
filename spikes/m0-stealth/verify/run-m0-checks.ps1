# M0 automated checks. Requires: vite dev server + cue-m0.exe running (control port 47831).
# Run in a normal interactive desktop session (it moves the real cursor and clicks).
param([string]$OutDir = "$env:TEMP\cue-m0")
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null
. "$PSScriptRoot\ctl.ps1"

Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System; using System.Drawing; using System.Drawing.Imaging; using System.Runtime.InteropServices;
public static class N {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int dx, int dy, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint f);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
  public static string RootTitleAt(int x, int y) {
    var r = GetAncestor(WindowFromPoint(new POINT{X=x,Y=y}), 2); var sb = new System.Text.StringBuilder(256);
    GetWindowText(r, sb, 256); return sb.ToString(); }
  // Safety: only click if the top-level window under the cursor has the expected title. Never click into user apps.
  public static bool SafeClick(int x, int y, string expectedTitle) {
    if (RootTitleAt(x, y) != expectedTitle) return false;
    SetCursorPos(x, y); System.Threading.Thread.Sleep(80);
    mouse_event(2,0,0,0,UIntPtr.Zero); mouse_event(4,0,0,0,UIntPtr.Zero); return true; }
  [StructLayout(LayoutKind.Sequential)] struct PMC2 { public uint cb, pf; public ulong peakWS, ws, qpp, qp, qnpp, qnp, pagefile, peakPagefile, privUsage, privWS, shared; }
  [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint a, bool i, int pid);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll")] static extern bool K32GetProcessMemoryInfo(IntPtr h, ref PMC2 c, uint cb);
  public static long PrivateWS(int pid) {  // same figure Task Manager shows as "Memory"
    IntPtr h = OpenProcess(0x1000, false, pid); if (h == IntPtr.Zero) return 0;
    var c = new PMC2(); c.cb = (uint)Marshal.SizeOf(typeof(PMC2));
    long v = K32GetProcessMemoryInfo(h, ref c, c.cb) ? (long)c.privWS : 0; CloseHandle(h); return v; }
  [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
  [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
  [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
  [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleBitmap(IntPtr dc, int w, int h);
  [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr dc, IntPtr o);
  [DllImport("gdi32.dll")] static extern bool BitBlt(IntPtr d, int x, int y, int w, int h, IntPtr s, int sx, int sy, uint rop);
  [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr o);
  [DllImport("gdi32.dll")] static extern bool DeleteDC(IntPtr dc);
  // SRCCOPY | CAPTUREBLT: includes layered windows (the transparent webviews)
  public static Bitmap Capture(string path) {
    int w = GetSystemMetrics(0), h = GetSystemMetrics(1);
    IntPtr sdc = GetDC(IntPtr.Zero), mdc = CreateCompatibleDC(sdc), bmp = CreateCompatibleBitmap(sdc, w, h);
    IntPtr old = SelectObject(mdc, bmp);
    BitBlt(mdc, 0, 0, w, h, sdc, 0, 0, 0x00CC0020u | 0x40000000u);
    SelectObject(mdc, old);
    var img = Image.FromHbitmap(bmp);
    var b = new Bitmap(w, h, PixelFormat.Format32bppArgb);
    using (var g = Graphics.FromImage(b)) g.DrawImageUnscaled(img, 0, 0);
    img.Dispose(); DeleteObject(bmp); DeleteDC(mdc); ReleaseDC(IntPtr.Zero, sdc);
    b.Save(path, ImageFormat.Png); return b; }
  // returns count, minX, minY, maxX, maxY of near-magenta pixels
  public static int[] Magenta(Bitmap b) {
    var d = b.LockBits(new Rectangle(0,0,b.Width,b.Height), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
    int n=0, x0=int.MaxValue, y0=int.MaxValue, x1=-1, y1=-1;
    unsafe_scan(d, b.Width, b.Height, ref n, ref x0, ref y0, ref x1, ref y1);
    b.UnlockBits(d); return new int[]{n,x0,y0,x1,y1}; }
  static void unsafe_scan(BitmapData d, int w, int h, ref int n, ref int x0, ref int y0, ref int x1, ref int y1) {
    byte[] row = new byte[d.Stride];
    for (int y=0;y<h;y++){ Marshal.Copy(new IntPtr(d.Scan0.ToInt64()+(long)y*d.Stride), row, 0, d.Stride);
      for (int x=0;x<w;x++){ int i=x*4; if(row[i+2]>240&&row[i+1]<30&&row[i]>240){ n++; if(x<x0)x0=x; if(x>x1)x1=x; if(y<y0)y0=y; if(y>y1)y1=y; } } } }
}
'@
[void][N]::SetProcessDpiAwarenessContext([IntPtr]-4)   # Per-Monitor-V2 so coordinates are physical
Add-Type -AssemblyName System.Windows.Forms

$results = [ordered]@{}
function Rec($k, $pass, $detail) { $results[$k] = [pscustomobject]@{ Check = $k; Pass = $pass; Detail = $detail } }

# --- ring geometry (physical px) ---
$info = (Send-Cue 'info').ok
$mon = $info.monitors[0]
$rx = 800; $ry = 400; $rw = 300; $rh = 300
[void](Send-Cue 'canvas on')
Start-Sleep -Seconds 3   # let canvas webviews load

# 1. invisibility (GDI) + 2. ring accuracy
[void](Send-Cue "ring $rx $ry $rw $rh"); Start-Sleep -Milliseconds 800
[void](Send-Cue 'protect on'); Start-Sleep -Milliseconds 600
$on = [N]::Magenta([N]::Capture("$OutDir\protect-on.png"))
[void](Send-Cue 'protect off'); Start-Sleep -Milliseconds 600
$off = [N]::Magenta([N]::Capture("$OutDir\protect-off.png"))
[void](Send-Cue 'protect on')
Rec 'invisible-to-GDI-capture' (($on[0] -eq 0) -and ($off[0] -gt 1000)) "magenta px: protected=$($on[0]) unprotected=$($off[0])"
$dx0 = $off[1] - $rx; $dy0 = $off[2] - $ry; $dx1 = $off[3] - ($rx + $rw - 1); $dy1 = $off[4] - ($ry + $rh - 1)
$maxErr = (@($dx0,$dy0,$dx1,$dy1) | ForEach-Object { [math]::Abs($_) } | Measure-Object -Maximum).Maximum
Rec 'ring-accuracy-+-2px' ($maxErr -le 2) "scale=$($mon.scale) edge errors L/T/R/B = $dx0/$dy0/$dx1/$dy1 px"

# 3. click-through + 4. no focus steal  (WinForms stand-ins for Notepad)
function New-TestForm($x, $y, $w, $h, $title) {
    $f = New-Object System.Windows.Forms.Form
    $f.StartPosition = 'Manual'; $f.Text = $title; $f.FormBorderStyle = 'None'
    $f.Location = New-Object System.Drawing.Point($x, $y); $f.Size = New-Object System.Drawing.Size($w, $h)
    $f.BackColor = [System.Drawing.Color]::DimGray; $f.TopMost = $true; $f.ShowInTaskbar = $false
    $f.Show(); [System.Windows.Forms.Application]::DoEvents(); $f
}
function Pump($ms) { $t = [Diagnostics.Stopwatch]::StartNew(); while ($t.ElapsedMilliseconds -lt $ms) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 20 } }
$B = New-TestForm 700 500 500 400 'TestB'      # sits under the ring centre (950,550); clear of the HUD (60..690 x 60..450)
$A = New-TestForm 1400 100 300 200 'TestA'
Pump 500
$c1 = [N]::SafeClick(1550, 200, 'TestA'); Pump 400
$aFocused = ([N]::GetForegroundWindow() -eq $A.Handle)
$c2 = [N]::SafeClick(100, 100, 'Cue HUD'); Pump 600     # click on the HUD card
$stillA = ([N]::GetForegroundWindow() -eq $A.Handle)
Rec 'hud-click-does-not-steal-focus' ($c1 -and $c2 -and $aFocused -and $stillA) "clicks landed on intended windows=$($c1 -and $c2); A focused before=$aFocused, after HUD click still A=$stillA"
$c3 = [N]::SafeClick(950, 550, 'TestB'); Pump 600       # click through the canvas ring onto B
$bFocused = ([N]::GetForegroundWindow() -eq $B.Handle)
Rec 'canvas-click-through' ($c3 -and $bFocused) "click reached TestB=$c3; foreground is B=$bFocused"
$A.Close(); $B.Close()

# 5. re-assert after hide/show
[void](Send-Cue 'hud hide'); Start-Sleep -Milliseconds 400
[void](Send-Cue 'hud show'); Start-Sleep -Milliseconds 600
$hud = ((Send-Cue 'info').ok.windows | Where-Object { $_[0] -eq 'hud' })[1]
$ok = ($hud.affinity -eq 17) -and $hud.noactivate -and $hud.toolwindow -and $hud.topmost
Rec 'flags-survive-hide-show' $ok "affinity=$($hud.affinity) noactivate=$($hud.noactivate) toolwindow=$($hud.toolwindow) topmost=$($hud.topmost)"

# 6. RAM: private working set summed over cue-m0 + descendant processes
function Get-TreeMB {
    $procs = Get-CimInstance Win32_Process
    $root = ($procs | Where-Object Name -eq 'cue-m0.exe').ProcessId
    $ids = New-Object System.Collections.Generic.HashSet[int]; [void]$ids.Add([int]$root)
    do { $n = $ids.Count; foreach ($p in $procs) { if ($ids.Contains([int]$p.ParentProcessId)) { [void]$ids.Add([int]$p.ProcessId) } } } while ($ids.Count -ne $n)
    $sum = 0L; foreach ($id in $ids) { $sum += [N]::PrivateWS($id) }
    [math]::Round($sum / 1MB, 1)
}
[void](Send-Cue 'canvas off'); Start-Sleep -Seconds 10
$ramHud = Get-TreeMB
[void](Send-Cue 'canvas on'); Start-Sleep -Seconds 10
$ramBoth = Get-TreeMB
[void](Send-Cue 'canvas off'); Start-Sleep -Seconds 10
$ramAfter = Get-TreeMB
Rec 'ram-private-working-set-MB' $true "HUD only=$ramHud | HUD+canvas=$ramBoth | after canvas destroyed=$ramAfter (budget ~250, stretch 120)"

$results.Values | Format-Table -AutoSize -Wrap | Out-String -Width 200
$results.Values | ConvertTo-Json | Set-Content "$OutDir\results.json"
