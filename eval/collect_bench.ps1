# Captures the raw material for the window-crop benchmark: for each app state, the visible frame of the window (what Cue
# crops for a tutorial target) at its default size and at a larger one, plus the window's UI Automation element dump.
# Output: eval\data\wc-bench\shots\*.png and raw.jsonl (untracked). Then build the items with:
#   ml-sidecar\.venv\Scripts\python.exe -m eval.build_bench
#   powershell -STA -NoProfile -ExecutionPolicy Bypass -File eval\collect_bench.ps1 [-Out eval\data\wc-bench]
# It opens Notepad, Calculator, Paint, Character Map and a few Windows Settings pages (never Home or About, which show
# account and device names), brings each to the front, and closes only the windows it opened. Leave the keyboard alone while
# it runs, and LOOK at every shot before using it (a window can still show something personal).
param([string]$Out = (Join-Path $PSScriptRoot 'data\wc-bench'), [string[]]$Only = @())  # -Only notepad,paint recaptures just those states and keeps the rest of raw.jsonl
. (Join-Path $PSScriptRoot 'collect_lib.ps1')
$Only = @($Only | ForEach-Object { $_ -split ',' } | Where-Object { $_ })  # -File passes "a,b" as one string

Assert-NotOpen @('Notepad$', '^Calculator$', 'Paint$', '^Character Map$', '^Settings$')
New-Item -ItemType Directory -Force (Join-Path $Out 'shots') | Out-Null
$raw = New-Object System.Collections.Generic.List[string]

function Capture-State([string]$state, [string]$exe, $win, [bool]$alsoBig) {
  $h = [IntPtr]$win.Current.NativeWindowHandle
  foreach ($label in @('default', 'big')) {
    if ($label -eq 'big') {
      if (-not $alsoBig) { continue }
      [void][C]::SetWindowPos($h, [IntPtr]::Zero, 60, 40, 1100, 760, 0x0004)  # SWP_NOZORDER
    }
    if (-not (Focus-Window $h)) { Write-Warning "$state ($label): could not bring the window to the front; skipped"; continue }
    Start-Sleep -Milliseconds 3500
    $rel = "shots/$state-$label.png"
    $f = Save-Frame $h (Join-Path $Out $rel)
    $els = Get-Elements $win $f
    $raw.Add(([ordered]@{ image = $rel; exe = $exe; state = $state; size = $label; elements = $els } | ConvertTo-Json -Compress -Depth 6))
    Write-Host ("{0} {1}: {2} elements" -f $state, $label, $els.Count)
  }
}

function Run-App([string]$state, [string]$exe, [string]$pattern, [scriptblock]$launch, [bool]$alsoBig, [scriptblock]$extra = $null) {
  if ($Only.Count -and -not ($Only | Where-Object { $state -like "$_*" })) { return }
  try {
    & $launch
    $win = Find-Window $pattern
    if ($exe -eq 'notepad.exe') {  # Notepad restores earlier tabs; never capture those
      $tabs = @($win.FindAll('Descendants', [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::TabItem)))
      if ($tabs.Count -gt 1) { Close-Window $win; throw "Notepad restored $($tabs.Count) tabs from an earlier session; skipped." }
    }
    Capture-State $state $exe $win $alsoBig
    if ($extra) { & $extra $win }
  } catch { Write-Warning "$state skipped: $($_.Exception.Message)" }
  finally { Get-TopWindows $pattern | ForEach-Object { Close-Window $_ }; Start-Sleep -Milliseconds 1500 }
}

Run-App 'notepad' 'notepad.exe' 'Notepad$' { Start-Process notepad.exe } $true
Run-App 'paint' 'mspaint.exe' 'Paint$' { Start-Process mspaint.exe } $true
Run-App 'charmap' 'charmap.exe' '^Character Map$' { Start-Process charmap.exe } $false
Run-App 'calc-standard' 'calculator.exe' '^Calculator$' { Start-Process calc.exe } $true {
  param($win)  # switch the same window to Scientific through its own navigation, then capture that state too
  try {
    $nav = $win.FindFirst('Descendants', [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, 'Open Navigation'))
    $nav.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke(); Start-Sleep -Seconds 1
    $sci = $win.FindFirst('Descendants', [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, 'Scientific Calculator'))
    $sci.GetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern).Select(); Start-Sleep -Seconds 2
    Capture-State 'calc-scientific' 'calculator.exe' $win $false
  } catch { Write-Warning "calc-scientific skipped: $($_.Exception.Message)" }
}
foreach ($page in 'display', 'easeofaccess-display', 'personalization-colors', 'taskbar', 'mousetouchpad', 'easeofaccess-mousepointer') {
  Run-App "settings-$page" 'systemsettings.exe' '^Settings$' ([scriptblock]::Create("Start-Process 'ms-settings:$page'")) $true
}

$rawPath = Join-Path $Out 'raw.jsonl'
$lines = @($raw)
if ($Only.Count -and (Test-Path $rawPath)) {  # keep earlier captures of the states we did not redo
  $redone = @($raw | ForEach-Object { ($_ | ConvertFrom-Json).state } | Select-Object -Unique)
  $kept = Get-Content $rawPath -Encoding UTF8 | Where-Object { $_.Trim() -and ($redone -notcontains ($_ | ConvertFrom-Json).state) }
  $lines = @($kept) + $lines
}
[IO.File]::WriteAllLines($rawPath, [string[]]$lines, (New-Object Text.UTF8Encoding($false)))
Write-Host "Wrote $($raw.Count) captures to $Out. Now look at every PNG in $Out\shots before building the items."
