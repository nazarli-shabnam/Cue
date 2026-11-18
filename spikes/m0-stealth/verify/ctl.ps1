# Spike-only helper: send one line command to the running cue-m0 control port, return parsed JSON reply.
function Send-Cue([string]$Line, [int]$TimeoutMs = 15000) {
    $c = New-Object System.Net.Sockets.TcpClient
    $c.Connect('127.0.0.1', 47831)
    $c.ReceiveTimeout = $TimeoutMs
    $s = $c.GetStream()
    $w = New-Object System.IO.StreamWriter($s); $w.AutoFlush = $true
    $r = New-Object System.IO.StreamReader($s)
    if (-not $env:CUE_M0_CONTROL_TOKEN) { throw 'Set CUE_M0_CONTROL_TOKEN (>=16 chars) before starting cue-m0.exe and this script.' }
    $w.WriteLine($env:CUE_M0_CONTROL_TOKEN)
    $w.WriteLine($Line)
    $reply = $r.ReadLine()
    $c.Close()
    $reply | ConvertFrom-Json
}
