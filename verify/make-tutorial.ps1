# Test tooling (not part of the app): build a window-relative click tutorial from UI Automation element names.
#   powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\make-tutorial.ps1 -Exe notepad.exe -Elements File,Edit,View -Out $env:APPDATA\dev.cue.app\tutorials\notepad-menus.json
# Each element becomes a "Click <name>" step whose rect is the element's bounds in DIPs from the window's top-left,
# so the tutorial keeps working when the window moves or the display scale changes.
param(
  [Parameter(Mandatory)][string]$Exe,
  [Parameter(Mandatory)][string[]]$Elements,
  [Parameter(Mandatory)][string]$Out,
  [string]$Title = "Generated tutorial"
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class D {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out RECT r, int sz);
  public static int[] Frame(IntPtr h) { RECT r; DwmGetWindowAttribute(h, 9, out r, 16); return new[] { r.L, r.T, r.R - r.L, r.B - r.T }; }
}
'@
[void][D]::SetProcessDpiAwarenessContext([IntPtr]-4)

$Elements = $Elements | ForEach-Object { $_ -split "," }  # -File passes File,Edit as one string
$name = [IO.Path]::GetFileNameWithoutExtension($Exe)
$proc = Get-Process -Name $name -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $proc) { throw "No visible window for $Exe. Start the app first." }
$root = [Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)
$frame = [D]::Frame($proc.MainWindowHandle)
$scale = [D]::GetDpiForWindow($proc.MainWindowHandle) / 96.0

$all = $root.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
$steps = foreach ($n in $Elements) {
  $el = @($all | Where-Object { $_.Current.Name -eq $n -and -not $_.Current.IsOffscreen }) | Select-Object -First 1
  if (-not $el) { Write-Warning "Element '$n' not found; skipped."; continue }
  $r = $el.Current.BoundingRectangle
  $rect = @([math]::Round(($r.X - $frame[0]) / $scale), [math]::Round(($r.Y - $frame[1]) / $scale), [math]::Round($r.Width / $scale), [math]::Round($r.Height / $scale))
  @{ instruction = "Click $n"; target = @{ window = @{ exe = $Exe }; rect = $rect }; expect = @{ kind = 'click'; button = 'left' } }
}
if (-not $steps) { throw "No elements found." }
New-Item -ItemType Directory -Force (Split-Path $Out) | Out-Null
$json = @{ version = 1; title = $Title; steps = @($steps) } | ConvertTo-Json -Depth 8
[IO.File]::WriteAllText($Out, $json, (New-Object Text.UTF8Encoding($false)))
Write-Host "Wrote $($steps.Count) steps to $Out"
