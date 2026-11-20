# Builds a small grounding dev set from real windows: a screenshot of each window plus ground-truth boxes from
# UI Automation element names. Output goes to eval\data\<name> (untracked). It opens Notepad and Windows Settings,
# brings them to the front for a moment and closes them again, so leave the keyboard alone while it runs.
#   powershell -STA -NoProfile -ExecutionPolicy Bypass -File eval\collect.ps1 [-Out eval\data\dev] [-PerWindow 40]
# The dev set is derived from UIA, so the uia method scores well on it by construction; it mainly measures the
# vision models on real Windows UIs. Compare methods on a hand-labelled set (e.g. ScreenSpot, eval only) for an unbiased number.
param(
  [string]$Out = (Join-Path $PSScriptRoot 'data\dev'),
  [int]$PerWindow = 40
)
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
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out RECT r, int sz);
  public static int[] Frame(IntPtr h) { RECT r; DwmGetWindowAttribute(h, 9, out r, 16); return new[] { r.L, r.T, r.R - r.L, r.B - r.T }; }
}
'@
[void][C]::SetProcessDpiAwarenessContext([IntPtr]-4)

# Never touch a window that was already open: Notepad restores your previous tabs and Settings shows account details.
foreach ($pat in '^Notepad$|- Notepad$', '^Settings$') {
  $open = @([Windows.Automation.AutomationElement]::RootElement.FindAll('Children', [Windows.Automation.Condition]::TrueCondition)) | Where-Object { $_.Current.Name -match $pat }
  if ($open) { throw "A window matching '$pat' is already open. Close it (and save your work) first; this script screenshots and closes the windows it opens." }
}

$roles = 'Button', 'MenuItem', 'TabItem', 'Hyperlink', 'CheckBox', 'RadioButton', 'ListItem', 'Edit', 'ComboBox', 'SplitButton'
$AE = [Windows.Automation.AutomationElement]

function Find-Window([string]$pattern, [int]$timeoutS = 15) {
  $end = (Get-Date).AddSeconds($timeoutS)
  while ((Get-Date) -lt $end) {
    $w = @($AE::RootElement.FindAll('Children', [Windows.Automation.Condition]::TrueCondition)) |
      Where-Object { $_.Current.Name -match $pattern -and $_.Current.NativeWindowHandle -ne 0 } | Select-Object -First 1
    if ($w) { return $w }
    Start-Sleep -Milliseconds 300
  }
  throw "Window '$pattern' did not appear"
}

function Collect([string]$app, [string]$pattern, [scriptblock]$launch, [scriptblock]$close, $items, $shots) {
  & $launch
  $win = Find-Window $pattern
  $h = [IntPtr]$win.Current.NativeWindowHandle
  if ($app -eq 'notepad') {  # Notepad restores earlier tabs into a new window; never screenshot those
    $tabs = @($win.FindAll('Descendants', [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::TabItem)))
    if ($tabs.Count -gt 1) { try { $win.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close() } catch {}; throw "Notepad restored $($tabs.Count) tabs from an earlier session; refusing to capture it." }
  }
  [void][C]::ShowWindow($h, 9)
  for ($i = 0; $i -lt 10 -and [C]::GetForegroundWindow() -ne $h; $i++) { [C]::keybd_event(0x12, 0, 0, [IntPtr]::Zero); [void][C]::SetForegroundWindow($h); [C]::keybd_event(0x12, 0, 2, [IntPtr]::Zero); Start-Sleep -Milliseconds 300 }
  if ([C]::GetForegroundWindow() -ne $h) { & $close $win; throw "Could not bring $app to the front; not capturing (the shot would show another window)." }
  Start-Sleep -Milliseconds 4000
  $f = [C]::Frame($h)
  $bmp = New-Object Drawing.Bitmap $f[2], $f[3]
  $g = [Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($f[0], $f[1], 0, 0, $bmp.Size); $g.Dispose()
  $rel = "shots/$app.png"
  $bmp.Save((Join-Path $Out $rel), [Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()

  $els = foreach ($e in $win.FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition)) {
    $c = $e.Current; $r = $c.BoundingRectangle; $role = $c.ControlType.ProgrammaticName -replace '^ControlType\.', ''
    if ($c.IsOffscreen -or -not $c.Name -or $c.Name.Length -gt 60 -or $r.Width -lt 8 -or $r.Height -lt 8) { continue }
    $x1 = ($r.X - $f[0]) / $f[2]; $y1 = ($r.Y - $f[1]) / $f[3]; $x2 = ($r.X + $r.Width - $f[0]) / $f[2]; $y2 = ($r.Y + $r.Height - $f[1]) / $f[3]
    if ($x1 -lt 0 -or $y1 -lt 0 -or $x2 -gt 1 -or $y2 -gt 1) { continue }
    [pscustomobject]@{ name = $c.Name; role = $role; bbox = @([math]::Round($x1, 5), [math]::Round($y1, 5), [math]::Round($x2, 5), [math]::Round($y2, 5)) }
  }
  $els = @($els)
  $unique = $els | Group-Object name | Where-Object { $_.Count -eq 1 } | ForEach-Object { $_.Group[0] }  # ambiguous names have no single ground truth
  $targets = @($unique | Where-Object { $roles -contains $_.role } | Select-Object -First $PerWindow)
  foreach ($t in $targets) {
    $items.Add([ordered]@{ image = $rel; instruction = "Click $($t.name)"; bbox = $t.bbox; app = $app; elements = $els })
  }
  Write-Host ("{0}: {1} elements, {2} items" -f $app, $els.Count, $targets.Count)
  & $close $win
}

New-Item -ItemType Directory -Force (Join-Path $Out 'shots') | Out-Null
$items = New-Object System.Collections.Generic.List[object]
$notepad = $null
Collect 'notepad' 'Notepad' { $script:notepad = Start-Process notepad.exe -PassThru } {
  param($w) try { $w.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close() } catch {}
} $items $null
Collect 'settings' '^Settings$' { Start-Process 'ms-settings:' } {
  param($w) try { $w.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close() } catch {}
} $items $null

$lines = $items | ForEach-Object { $_ | ConvertTo-Json -Compress -Depth 6 }
[IO.File]::WriteAllLines((Join-Path $Out 'items.jsonl'), [string[]]$lines, (New-Object Text.UTF8Encoding($false)))
Write-Host "Wrote $($items.Count) items to $Out"
