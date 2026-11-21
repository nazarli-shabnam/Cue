# Shared helpers for the eval collectors (dot-source this file). Capture the DWM visible frame of a window, the same
# crop Cue takes of its target window, and dump the window's named on-screen UI Automation elements.
# Rules every collector follows: never touch a window that was already open (apps restore earlier documents and Settings
# shows account details), only close windows it opened, and bring the window to the front before capturing.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class C {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, int flags, IntPtr extra);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hgt, uint flags);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out RECT r, int sz);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
  public static int[] Outer(IntPtr h) { RECT r; GetWindowRect(h, out r); return new[] { r.L, r.T, r.R - r.L, r.B - r.T }; }
  public static int[] Frame(IntPtr h) { RECT r; DwmGetWindowAttribute(h, 9, out r, 16); return new[] { r.L, r.T, r.R - r.L, r.B - r.T }; }
}
'@
[void][C]::SetProcessDpiAwarenessContext([IntPtr]-4)
$script:AE = [Windows.Automation.AutomationElement]

function Get-TopWindows([string]$pattern) {
  @($script:AE::RootElement.FindAll('Children', [Windows.Automation.Condition]::TrueCondition)) | Where-Object { $_.Current.Name -match $pattern }
}

function Assert-NotOpen([string[]]$patterns) {
  foreach ($pat in $patterns) {
    if (Get-TopWindows $pat) { throw "A window matching '$pat' is already open. Close it (and save your work) first; this script screenshots and closes the windows it opens." }
  }
}

function Find-Window([string]$pattern, [int]$timeoutS = 20) {
  $end = (Get-Date).AddSeconds($timeoutS)
  while ((Get-Date) -lt $end) {
    $w = Get-TopWindows $pattern | Where-Object { $_.Current.NativeWindowHandle -ne 0 } | Select-Object -First 1
    if ($w) { return $w }
    Start-Sleep -Milliseconds 300
  }
  throw "Window '$pattern' did not appear"
}

function Close-Window($win) { try { $win.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close() } catch {} }

# Bring the window to the front (the Alt key press lets SetForegroundWindow through); false if it never got there.
function Focus-Window([IntPtr]$h) {
  [void][C]::ShowWindow($h, 9)
  for ($i = 0; $i -lt 10 -and [C]::GetForegroundWindow() -ne $h; $i++) {
    [C]::keybd_event(0x12, 0, 0, [IntPtr]::Zero); [void][C]::SetForegroundWindow($h); [C]::keybd_event(0x12, 0, 2, [IntPtr]::Zero); Start-Sleep -Milliseconds 300
  }
  # the Alt tap can pop up key tips (F, E, V ...) over the window; Escape dismisses them before we screenshot
  [C]::keybd_event(0x1B, 0, 0, [IntPtr]::Zero); [C]::keybd_event(0x1B, 0, 2, [IntPtr]::Zero); Start-Sleep -Milliseconds 400
  return ([C]::GetForegroundWindow() -eq $h)
}

# Save the window's visible frame as a PNG and return the frame (x, y, w, h in physical pixels).
function Save-Frame([IntPtr]$h, [string]$path) {
  $f = [C]::Frame($h)
  $bmp = New-Object Drawing.Bitmap $f[2], $f[3]
  $g = [Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($f[0], $f[1], 0, 0, $bmp.Size); $g.Dispose()
  New-Item -ItemType Directory -Force (Split-Path $path) | Out-Null
  $bmp.Save($path, [Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
  return $f
}

# Like Save-Frame, but renders the window itself (PrintWindow, full content) instead of copying the screen, so nothing that
# overlaps it (a video, another window, Task View) can end up in the picture.
function Save-FrameClean([IntPtr]$h, [string]$path) {
  $f = [C]::Frame($h); $o = [C]::Outer($h)
  $full = New-Object Drawing.Bitmap $o[2], $o[3]
  $g = [Drawing.Graphics]::FromImage($full); $hdc = $g.GetHdc()
  [void][C]::PrintWindow($h, $hdc, 2); $g.ReleaseHdc($hdc); $g.Dispose()
  $rect = New-Object Drawing.Rectangle ($f[0] - $o[0]), ($f[1] - $o[1]), $f[2], $f[3]
  $bmp = $full.Clone($rect, $full.PixelFormat); $full.Dispose()
  New-Item -ItemType Directory -Force (Split-Path $path) | Out-Null
  $bmp.Save($path, [Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
  return $f
}

# Named, on-screen, non-tiny elements with bounds normalized to the frame; elements outside the frame are dropped.
function Get-Elements($win, $f) {
  $els = foreach ($e in $win.FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition)) {
    $c = $e.Current; $r = $c.BoundingRectangle; $role = $c.ControlType.ProgrammaticName -replace '^ControlType\.', ''
    if ($c.IsOffscreen -or -not $c.Name -or $c.Name.Length -gt 60 -or $r.Width -lt 8 -or $r.Height -lt 8) { continue }
    $x1 = ($r.X - $f[0]) / $f[2]; $y1 = ($r.Y - $f[1]) / $f[3]; $x2 = ($r.X + $r.Width - $f[0]) / $f[2]; $y2 = ($r.Y + $r.Height - $f[1]) / $f[3]
    if ($x1 -lt 0 -or $y1 -lt 0 -or $x2 -gt 1 -or $y2 -gt 1) { continue }
    [pscustomobject]@{ name = $c.Name; role = $role; bbox = @([math]::Round($x1, 5), [math]::Round($y1, 5), [math]::Round($x2, 5), [math]::Round($y2, 5)) }
  }
  return @($els)
}
