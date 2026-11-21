# (Windows are rendered with PrintWindow, so overlapping windows cannot appear in a shot; still look at every one.)
# Captures TRAINING material for the icon ranker: freshly launched, clean instances of a few apps at several window sizes,
# each with the window's UI Automation element dump (names + boxes). Same capture as the benchmark collector (the DWM visible
# frame, i.e. the crop Cue takes of its target window), but a different, wider state set and window sizes, so it does not
# reproduce the benchmark's images.
#   powershell -STA -NoProfile -ExecutionPolicy Bypass -File eval\harvest.ps1 [-Out eval\data\harvest] [-Only edge,vscode]
# Rules (same as every collector): never touch a window that was already open (an app that is already running is SKIPPED, not
# reused), start browsers and VS Code with a throwaway profile folder (no accounts, history or recent items), close only the
# windows it opened, and keep the keyboard alone while it runs. Output (untracked): <Out>\shots\*.png and raw.jsonl.
# LOOK at every shot before using it; delete shots that show anything personal and rerun the builder.
param([string]$Out = (Join-Path $PSScriptRoot 'data\harvest'), [string[]]$Only = @())
. (Join-Path $PSScriptRoot 'collect_lib.ps1')
$Only = @($Only | ForEach-Object { $_ -split ',' } | Where-Object { $_ })  # -File passes "a,b" as one string

New-Item -ItemType Directory -Force (Join-Path $Out 'shots') | Out-Null
$tmp = Join-Path $env:TEMP ("cue-harvest-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force $tmp | Out-Null
$raw = New-Object System.Collections.Generic.List[string]
# window sizes (x, y, w, h); none equals the benchmark's 1100x760, and "default" is whatever the app opens with
$sizes = [ordered]@{ default = $null; compact = @(40, 30, 820, 600); wide = @(30, 20, 1360, 820); tall = @(120, 10, 760, 940) }

function Capture-State([string]$app, [string]$state, $win, [string[]]$labels) {
  $h = [IntPtr]$win.Current.NativeWindowHandle
  foreach ($label in $labels) {
    $sz = $sizes[$label]
    if ($sz) { [void][C]::SetWindowPos($h, [IntPtr]::Zero, $sz[0], $sz[1], $sz[2], $sz[3], 0x0004) }
    if (-not (Focus-Window $h)) { Write-Warning "$state ($label): window not in front (capture does not need it)" }
    Start-Sleep -Milliseconds 3000
    $rel = "shots/$state-$label.png"
    $f = Save-FrameClean $h (Join-Path $Out $rel)
    $els = Get-Elements $win $f
    if ($els.Count -eq 0) { Start-Sleep -Seconds 3; $f = Save-FrameClean $h (Join-Path $Out $rel); $els = Get-Elements $win $f }  # tree not ready yet
    if ($els.Count -eq 0) { Write-Warning "$state ($label): no UI Automation elements; skipped"; Remove-Item (Join-Path $Out $rel); continue }
    $raw.Add(([ordered]@{ image = $rel; app = $app; state = $state; size = $label; elements = $els } | ConvertTo-Json -Compress -Depth 6))
    Write-Host ("{0} {1}: {2} elements" -f $state, $label, $els.Count)
  }
}

function Run-App([string]$app, [string]$state, [string]$pattern, [scriptblock]$launch, [string[]]$labels, [scriptblock]$extra = $null) {
  if ($Only.Count -and -not ($Only | Where-Object { $state -like "$_*" -or $app -like "$_*" })) { return }
  if (Get-TopWindows $pattern) { Write-Warning "$state skipped: a window matching '$pattern' is already open (never touched)"; return }
  try {
    & $launch
    $win = Find-Window $pattern 30
    if ($app -eq 'notepad') {  # Notepad restores earlier tabs; never capture those
      $tabs = @($win.FindAll('Descendants', [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::TabItem)))
      if ($tabs.Count -gt 1) { Close-Window $win; throw "Notepad restored $($tabs.Count) tabs from an earlier session; skipped." }
    }
    Capture-State $app $state $win $labels
    if ($extra) { & $extra $win }
  } catch { Write-Warning "$state skipped: $($_.Exception.Message)" }
  finally { Get-TopWindows $pattern | ForEach-Object { Close-Window $_ }; Start-Sleep -Milliseconds 2000 }
}

$all = @('default', 'compact', 'wide', 'tall')
Run-App 'notepad' 'notepad' 'Notepad$' { Start-Process notepad.exe } $all
Run-App 'paint' 'paint' 'Paint$' { Start-Process mspaint.exe } $all
Run-App 'calculator' 'calc-standard' '^Calculator$' { Start-Process calc.exe } $all {
  param($win)  # same window, other modes through its own navigation
  foreach ($mode in @(@('Scientific Calculator', 'calc-scientific'), @('Programmer Calculator', 'calc-programmer'))) {
    try {
      $nav = $win.FindFirst('Descendants', [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, 'Open Navigation'))
      if ($nav) { $nav.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke(); Start-Sleep -Seconds 1 }
      $item = $win.FindFirst('Descendants', [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, $mode[0]))
      $item.GetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern).Select(); Start-Sleep -Seconds 2
      Capture-State 'calculator' $mode[1] $win @('default', 'wide')
    } catch { Write-Warning "$($mode[1]) skipped: $($_.Exception.Message)" }
  }
}
# File Explorer on a system folder; the navigation pane can show account/pinned items, so these shots are reviewed hard
Run-App 'explorer' 'explorer' '^Windows( - File Explorer)?$' { Start-Process explorer.exe 'C:\Windows' } $all
# Browsers: throwaway profile, blank page, accessibility tree on
Run-App 'edge' 'edge' 'Edge$' { Start-Process msedge -ArgumentList "--user-data-dir=`"$tmp\edge`"", '--no-first-run', '--no-default-browser-check', '--force-renderer-accessibility', 'about:blank' } $all
Run-App 'chrome' 'chrome' 'Google Chrome$' { Start-Process chrome -ArgumentList "--user-data-dir=`"$tmp\chrome`"", '--no-first-run', '--no-default-browser-check', '--force-renderer-accessibility', 'about:blank' } $all
# Not harvested on purpose: Windows Settings (the sidebar always shows the account name and email) and VS Code (its Welcome page
# lists recent folders from outside the throwaway profile).

try { if ($tmp.StartsWith($env:TEMP) -and (Split-Path $tmp -Leaf).StartsWith('cue-harvest-')) { Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue } } catch {}
$rawPath = Join-Path $Out 'raw.jsonl'
$lines = @($raw)
if ($Only.Count -and (Test-Path $rawPath)) {  # keep earlier captures of the states we did not redo
  $redone = @($raw | ForEach-Object { ($_ | ConvertFrom-Json).state } | Select-Object -Unique)
  $kept = Get-Content $rawPath -Encoding UTF8 | Where-Object { $_.Trim() -and ($redone -notcontains ($_ | ConvertFrom-Json).state) }
  $lines = @($kept) + $lines
}
[IO.File]::WriteAllLines($rawPath, [string[]]$lines, (New-Object Text.UTF8Encoding($false)))
Write-Host "Wrote $($raw.Count) captures to $Out. Now look at every PNG in $Out\shots before using them."
