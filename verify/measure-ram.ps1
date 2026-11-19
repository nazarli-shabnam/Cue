# RAM measurement: private working set (what Task Manager shows as "Memory") summed over cue.exe + all descendants
# (the WebView2 processes). Fresh process per run. Build the embedded-frontend exe first:
#   pnpm exec vite build; cd src-tauri; cargo build --features tauri/custom-protocol
# Usage: powershell -NoProfile -File verify\measure-ram.ps1 [-Runs 3] [-SettleSec 15]
param([int]$Runs = 3, [int]$SettleSec = 15, [string]$Exe = "$PSScriptRoot\..\src-tauri\target\debug\cue.exe")
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class M {
  [StructLayout(LayoutKind.Sequential)] struct PMC2 { public uint cb, pf; public ulong peakWS, ws, qpp, qp, qnpp, qnp, pagefile, peakPagefile, privUsage, privWS, shared; }
  [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint a, bool i, int pid);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll")] static extern bool K32GetProcessMemoryInfo(IntPtr h, ref PMC2 c, uint cb);
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  // which: 0 = private working set (Task Manager 'Memory', noisy: Windows trims idle processes), 1 = private commit (stable upper bound)
  public static long Private(int pid, int which) { IntPtr h = OpenProcess(0x1000, false, pid); if (h == IntPtr.Zero) return 0;
    var c = new PMC2(); c.cb = (uint)Marshal.SizeOf(typeof(PMC2)); long v = 0; if (K32GetProcessMemoryInfo(h, ref c, c.cb)) v = (long)(which == 0 ? c.privWS : c.privUsage); CloseHandle(h); return v; }
  public static void Chord(byte[] mods, byte key) { foreach (var m in mods) keybd_event(m,0,0,UIntPtr.Zero);
    keybd_event(key,0,0,UIntPtr.Zero); keybd_event(key,0,2,UIntPtr.Zero); for (int i=mods.Length-1;i>=0;i--) keybd_event(mods[i],0,2,UIntPtr.Zero); }
}
'@

function Get-TreeMB([int]$rootPid) {
    $procs = Get-CimInstance Win32_Process
    $ids = New-Object System.Collections.Generic.HashSet[int]; [void]$ids.Add($rootPid)
    do { $n = $ids.Count; foreach ($p in $procs) { if ($ids.Contains([int]$p.ParentProcessId)) { [void]$ids.Add([int]$p.ProcessId) } } } while ($ids.Count -ne $n)
    $ws = 0L; $commit = 0L; foreach ($id in $ids) { $ws += [M]::Private($id, 0); $commit += [M]::Private($id, 1) }
    [pscustomobject]@{ WS = [math]::Round($ws / 1MB, 1); Commit = [math]::Round($commit / 1MB, 1); Procs = $ids.Count }
}

if (-not (Test-Path $Exe)) { throw "exe not found: $Exe" }
$rows = @()
for ($i = 1; $i -le $Runs; $i++) {
    Get-Process cue -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 2
    $p = Start-Process $Exe -PassThru
    Start-Sleep -Seconds $SettleSec
    $pill = Get-TreeMB $p.Id
    [M]::Chord([byte[]](0x11, 0x10), 0x20); Start-Sleep -Seconds 8          # Ctrl+Shift+Space: open card (loads highlighter)
    $card = Get-TreeMB $p.Id
    [M]::Chord([byte[]](0x11, 0x10), 0x54); Start-Sleep -Seconds 10         # Ctrl+Shift+T: Tutor mode (canvas window)
    $tutor = Get-TreeMB $p.Id
    $rows += [pscustomobject]@{ Run = $i; 'Pill WS' = $pill.WS; 'Pill commit' = $pill.Commit; 'Card WS' = $card.WS; 'Card commit' = $card.Commit; 'Tutor WS' = $tutor.WS; 'Tutor commit' = $tutor.Commit; Procs = $tutor.Procs }
    Stop-Process -Id $p.Id -Force
}
$rows | Format-Table -AutoSize | Out-String
$med = { param($v) ($v | Sort-Object)[[int][math]::Floor(($v.Count - 1) / 2)] }
"median WS (MB, noisy)    pill: $(& $med ($rows.'Pill WS')) | card: $(& $med ($rows.'Card WS')) | tutor+canvas: $(& $med ($rows.'Tutor WS'))"
"median commit (MB, stable) pill: $(& $med ($rows.'Pill commit')) | card: $(& $med ($rows.'Card commit')) | tutor+canvas: $(& $med ($rows.'Tutor commit'))   (budget ~250, stretch 120)"
