# M12 live check: the hide-HUD chord, the cursor companion (windows, idle cost) and screenshots of the guide at rest, hovering on a
# small control and tracing a large one. Screenshots are for LOOKING at (the overlay is invisible to capture in release builds).
#   powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\run-m12-checks.ps1
# Needs the embedded debug build:  pnpm exec vite build; cd src-tauri; cargo build --features tauri/custom-protocol
# Opens its own Notepad (closes only that one) and refuses to run if one is open. Uses a throwaway config folder.
param([string]$Exe = "$PSScriptRoot\..\src-tauri\target\debug\cue.exe", [string]$OutDir = "$env:TEMP\cue-m12")
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null
$Exe = (Resolve-Path $Exe).Path
$results = @()
function Check($name, $ok, $detail = '') { $script:results += [pscustomobject]@{ Name = $name; Ok = [bool]$ok; Detail = $detail }; Write-Host ("{0,-4} {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail) }
Add-Type -ReferencedAssemblies System.Windows.Forms, System.Drawing -TypeDefinition @'
using System; using System.Drawing; using System.Runtime.InteropServices; using System.Text; using System.Windows.Forms;
public static class Dev {
  [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr l);
  [DllImport("user32.dll")] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  delegate bool EnumProc(IntPtr h, IntPtr l);
  public static void Init() { SetProcessDPIAware(); }
  public static void Chord(byte[] mods, byte key) {
    foreach (var m in mods) keybd_event(m, 0, 0, UIntPtr.Zero);
    keybd_event(key, 0, 0, UIntPtr.Zero); keybd_event(key, 0, 2, UIntPtr.Zero);
    foreach (var m in mods) keybd_event(m, 0, 2, UIntPtr.Zero);
  }
  public static void Click(int x, int y) { SetCursorPos(x, y); System.Threading.Thread.Sleep(80); mouse_event(2, 0, 0, 0, UIntPtr.Zero); mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
  public static int Windows(int pid, string title) {
    int n = 0;
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); var sb = new StringBuilder(64); GetWindowText(h, sb, 64); if (p == pid && sb.ToString() == title && IsWindowVisible(h)) n++; return true; }, IntPtr.Zero);
    return n;
  }
  public static void Save(string path) {
    var b = Screen.PrimaryScreen.Bounds;
    using (var bmp = new Bitmap(b.Width, b.Height)) { using (var g = Graphics.FromImage(bmp)) g.CopyFromScreen(b.X, b.Y, 0, 0, bmp.Size); bmp.Save(path, System.Drawing.Imaging.ImageFormat.Png); }
  }
}
'@
[Dev]::Init()
$VK_CTRL = 0x11; $VK_ALT = 0x12; $VK_BACK = 0x08
$log = Join-Path $OutDir 'cue.log'

function Start-Cue($config, $tutorial) {
  Get-Process cue -ErrorAction SilentlyContinue | ForEach-Object { try { $_.Kill(); $_.WaitForExit(3000) } catch {} }
  $bundle = Join-Path (Split-Path $Exe) 'cue-sidecar'
  if (Test-Path $bundle) { Remove-Item -Recurse -Force $bundle }   # a packaged sidecar would shadow the venv
  Remove-Item $log -ErrorAction SilentlyContinue
  $env:CUE_CONFIG_DIR = $config; $env:CUE_UNPROTECTED = '1'
  if ($tutorial) { $env:CUE_TUTORIAL = $tutorial }
  $c = Start-Process -FilePath $Exe -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $OutDir 'out.log') -WindowStyle Hidden
  Remove-Item Env:CUE_CONFIG_DIR, Env:CUE_UNPROTECTED, Env:CUE_TUTORIAL -ErrorAction SilentlyContinue
  $c
}
function Quiet { param($v) }
function Wait-Log($pattern, $sec = 30) { $end = (Get-Date).AddSeconds($sec); while ((Get-Date) -lt $end) { $t = [string](Get-Content -Raw $log -ErrorAction SilentlyContinue); if ($t -match $pattern) { return $true }; Start-Sleep -Milliseconds 200 }; return $false }
function Tree-Snapshot($rootPid) {
  $ids = @($rootPid); $all = Get-CimInstance Win32_Process
  do { $more = @($all | Where-Object { $ids -contains $_.ParentProcessId -and $ids -notcontains $_.ProcessId } | ForEach-Object { $_.ProcessId }); $ids += $more } while ($more.Count)
  $h = @{}; foreach ($i in $ids) { try { $p = Get-Process -Id $i -ErrorAction Stop; $h[$i] = @{ Name = $p.ProcessName; Cpu = $p.TotalProcessorTime.TotalSeconds } } catch {} }
  $h
}
function Tree-Cpu($rootPid) {
  $ids = @($rootPid); $all = Get-CimInstance Win32_Process
  do { $more = @($all | Where-Object { $ids -contains $_.ParentProcessId -and $ids -notcontains $_.ProcessId } | ForEach-Object { $_.ProcessId }); $ids += $more } while ($more.Count)
  ($ids | ForEach-Object { try { (Get-Process -Id $_ -ErrorAction Stop).TotalProcessorTime.TotalSeconds } catch { 0 } } | Measure-Object -Sum).Sum
}

if (Get-Process notepad -ErrorAction SilentlyContinue) { throw 'Notepad is already running. Close it (and save your work) first; this check opens and closes its own window.' }
$t0 = Get-Date
$cfgOn = Join-Path $OutDir 'config-on'; $cfgOff = Join-Path $OutDir 'config-off'
foreach ($d in $cfgOn, $cfgOff) { Remove-Item -Recurse -Force $d -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force $d | Out-Null }
'{"companion": false}' | Set-Content -Encoding ASCII (Join-Path $cfgOff 'settings.json')
try {
  Start-Process notepad.exe | Out-Null
  Start-Sleep -Seconds 3
  # a terminal that stays in front would receive the injected click (and hide Notepad in the screenshots)
  function Show-Notepad { [void](New-Object -ComObject WScript.Shell).AppActivate('Notepad'); Start-Sleep -Milliseconds 500 }
  Show-Notepad

  # 1) companion off: no overlay windows
  $c = Start-Cue $cfgOff $null
  Check 'cue starts' (Wait-Log 'sidecar ready' 60)
  Start-Sleep -Seconds 2
  Check 'companion off: no companion window' ([Dev]::Windows($c.Id, 'Cue Companion') -eq 0)

  # 2) the hide chord toggles the HUD both ways, also while it is hidden
  [Dev]::Chord(@($VK_CTRL), 0x20); Start-Sleep -Milliseconds 600
  Check 'Ctrl+Space hides the HUD' ([string](Get-Content -Raw $log) -match 'hud visible=false')
  [Dev]::Chord(@($VK_CTRL), 0x20); Start-Sleep -Milliseconds 600
  Check 'Ctrl+Space brings it back while hidden' ([string](Get-Content -Raw $log) -match 'hud visible=true')

  # 3) companion on (default): canvases exist, the guide rests beside the cursor, idle cost is small
  $c = Start-Cue $cfgOn $null
  Check 'cue starts (companion on)' (Wait-Log 'sidecar ready' 60)
  Start-Sleep -Seconds 8   # let the window finish loading before measuring cost
  Check 'companion on: one small companion window, no full-screen canvas' ([Dev]::Windows($c.Id, 'Cue Companion') -eq 1 -and [Dev]::Windows($c.Id, 'Cue Canvas') -eq 0)
  [void][Dev]::SetCursorPos(600, 500); Start-Sleep -Milliseconds 1200
  [Dev]::Save((Join-Path $OutDir 'rest.png'))
  $a = Tree-Cpu $c.Id; Start-Sleep -Seconds 6; $b = Tree-Cpu $c.Id
  Write-Host ("INFO idle cpu with companion on: {0:N1}% of one core over 6 s (cursor still)" -f (($b - $a) / 6 * 100))
  $a = Tree-Cpu $c.Id; $snapA = Tree-Snapshot $c.Id
  $end = (Get-Date).AddSeconds(6); $k = 0
  while ((Get-Date) -lt $end) { $k += 0.15; [void][Dev]::SetCursorPos([int](700 + 300 * [math]::Cos($k)), [int](500 + 200 * [math]::Sin($k))); Start-Sleep -Milliseconds 16 }
  $b = Tree-Cpu $c.Id
  Write-Host ("INFO cpu while the cursor moves: {0:N1}% of one core over 6 s" -f (($b - $a) / 6 * 100))
  $snapB = Tree-Snapshot $c.Id
  foreach ($i in $snapB.Keys) { if ($snapA.ContainsKey($i)) { $d = ($snapB[$i].Cpu - $snapA[$i].Cpu) / 6 * 100; if ($d -ge 1) { Write-Host ("INFO   {0} ({1}): {2:N1}%" -f $snapB[$i].Name, $i, $d) } } }

  # 4) a tutorial: small control (File, hover) then a large area (trace)
  $tut = Join-Path $OutDir 'tut.json'
  @{ version = 1; title = 'M12 look'; steps = @(
    @{ instruction = 'Open the File menu'; target = @{ window = @{ exe = 'notepad.exe' }; find = 'File' }; expect = @{ kind = 'click'; button = 'left' } },
    @{ instruction = 'Click in the text area'; target = @{ window = @{ exe = 'notepad.exe' }; rect = @(30, 120, 520, 260) }; expect = @{ kind = 'click'; button = 'left' } }
  ) } | ConvertTo-Json -Depth 8 | Set-Content -Encoding ASCII $tut
  $c = Start-Cue $cfgOn $tut
  Check 'step 1 found (UI Automation or text)' (Wait-Log "found 'File' via (uia|text)" 90) ([string]((Get-Content $log | Where-Object { $_ -match "found 'File'" }) | Select-Object -First 1))
  Show-Notepad
  Start-Sleep -Milliseconds 1500
  [Dev]::Save((Join-Path $OutDir 'hover.png'))
  $m = [regex]::Match([string](Get-Content -Raw $log), "found 'File' via \w+ in \d+ ms rect=\[(\d+),(\d+),(\d+),(\d+)\]")
  if ($m.Success) {
    [Dev]::Click([int]$m.Groups[1].Value + [int]([int]$m.Groups[3].Value / 2), [int]$m.Groups[2].Value + [int]([int]$m.Groups[4].Value / 2))
    Start-Sleep -Milliseconds 400
    [Dev]::Chord(@(), 0x1B)   # close the menu again
    Check 'a real click on the File menu advances to step 2' (Wait-Log 'step 2/2' 10)
    Start-Sleep -Milliseconds 300
    [Dev]::Save((Join-Path $OutDir 'trace-midway.png'))
    Start-Sleep -Milliseconds 1500
    [Dev]::Save((Join-Path $OutDir 'trace-done.png'))
  } else { Check 'File rect found in the log' $false }
  Check 'during a tutorial the canvas owns the guide (companion window hidden)' ([Dev]::Windows($c.Id, 'Cue Canvas') -ge 1 -and [Dev]::Windows($c.Id, 'Cue Companion') -eq 0) ("canvas=" + [Dev]::Windows($c.Id, 'Cue Canvas') + " companion=" + [Dev]::Windows($c.Id, 'Cue Companion'))
  Write-Host "Screenshots in $OutDir : rest.png hover.png trace-midway.png trace-done.png"
} finally {
  Get-Process cue -ErrorAction SilentlyContinue | ForEach-Object { try { $_.Kill() } catch {} }
  Get-Process notepad -ErrorAction SilentlyContinue | Where-Object { $_.StartTime -gt $t0 } | ForEach-Object { try { $_.Kill() } catch {} }
}
$bad = @($results | Where-Object { -not $_.Ok }).Count
Write-Host ("`n{0}/{1} checks passed" -f ($results.Count - $bad), $results.Count)
exit $bad
