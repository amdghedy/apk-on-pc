# probe.ps1 - talk to the APKPC helper from Windows PowerShell.
#
# Usage (from the folder holding this file):
#   powershell -ExecutionPolicy Bypass -File .\probe.ps1 ping
#   powershell -ExecutionPolicy Bypass -File .\probe.ps1 selftest
#   powershell -ExecutionPolicy Bypass -File .\probe.ps1 createh264 1280 800 160
#   powershell -ExecutionPolicy Bypass -File .\probe.ps1 h264 6 10 out.h264
#   powershell -ExecutionPolicy Bypass -File .\probe.ps1 taphelp
#
# Needs no Python and no modules. Windows PowerShell 5.1 is enough.

param(
    [Parameter(Mandatory = $true, Position = 0)][string]$Command,
    [Parameter(ValueFromRemainingArguments = $true)][string[]]$Rest
)

$ErrorActionPreference = 'Stop'
$ServerHost = '127.0.0.1'
$ServerPort = 27183

function Open-Conn {
    $client = New-Object System.Net.Sockets.TcpClient
    try {
        $client.Connect($ServerHost, $ServerPort)
    } catch {
        throw "Cannot reach the helper on 127.0.0.1:$ServerPort. Is the app running and is the forward set? See step 3 of RUNBOOK.md."
    }
    $client.NoDelay = $true
    return $client
}

function Read-BE32([byte[]]$b, [int]$off) {
    $tmp = New-Object byte[] 4
    $tmp[0] = $b[$off + 3]; $tmp[1] = $b[$off + 2]; $tmp[2] = $b[$off + 1]; $tmp[3] = $b[$off]
    return [System.BitConverter]::ToUInt32($tmp, 0)
}

function Read-Exact([System.IO.Stream]$stream, [int]$count) {
    $buf = New-Object byte[] $count
    $got = 0
    while ($got -lt $count) {
        $n = $stream.Read($buf, $got, $count - $got)
        if ($n -le 0) { throw "Connection closed after $got of $count bytes." }
        $got += $n
    }
    return $buf
}

function Read-Line([System.IO.Stream]$stream) {
    $sb = New-Object System.Text.StringBuilder
    $one = New-Object byte[] 1
    while ($true) {
        $n = $stream.Read($one, 0, 1)
        if ($n -le 0) { break }
        if ($one[0] -eq 10) { break }
        [void]$sb.Append([char]$one[0])
    }
    return $sb.ToString()
}

function Send-Cmd([string]$line) {
    $client = Open-Conn
    $stream = $client.GetStream()
    $bytes = [System.Text.Encoding]::ASCII.GetBytes($line + "`n")
    $stream.Write($bytes, 0, $bytes.Length)
    $stream.Flush()
    $reply = Read-Line $stream
    return @{ Client = $client; Stream = $stream; Reply = $reply }
}

function Convert-AvccToAnnexB([byte[]]$payload) {
    $out = New-Object System.Collections.Generic.List[byte]
    $i = 0
    while ($i + 4 -le $payload.Length) {
        $len = Read-BE32 $payload $i
        $i += 4
        if ($len -le 0 -or ($i + $len) -gt $payload.Length) { break }
        $out.Add(0); $out.Add(0); $out.Add(0); $out.Add(1)
        for ($k = 0; $k -lt $len; $k++) { $out.Add($payload[$i + $k]) }
        $i += $len
    }
    return $out.ToArray()
}

switch ($Command.ToLower()) {
    'ping'     { (Send-Cmd 'PING').Reply }
    'info'     { (Send-Cmd 'INFO').Reply }
    'version'  { (Send-Cmd 'VERSION').Reply }
    'list'     { (Send-Cmd 'LIST').Reply }
    'reset'    { (Send-Cmd 'RESET').Reply }
    'selftest' { (Send-Cmd 'SELFTEST').Reply }
    'destroy'  {
        if (-not $Rest -or $Rest.Count -lt 1) { throw "usage: probe.ps1 destroy <displayId>" }
        (Send-Cmd ("DESTROY " + $Rest[0])).Reply
    }
    'create' {
        if ($Rest.Count -lt 3) { throw "usage: probe.ps1 create <width> <height> <dpi>" }
        (Send-Cmd ("CREATE " + ($Rest -join ' '))).Reply
    }
    'createh264' {
        if ($Rest.Count -lt 3) { throw "usage: probe.ps1 createh264 <width> <height> <dpi> [bitrate] [fps]" }
        (Send-Cmd ("CREATEH264 " + ($Rest -join ' '))).Reply
    }
    'h264' {
        if ($Rest.Count -lt 2) { throw "usage: probe.ps1 h264 <displayId> <seconds> [outfile]" }
        $id = $Rest[0]
        $seconds = [double]$Rest[1]
        $outfile = if ($Rest.Count -ge 3) { $Rest[2] } else { "out.h264" }
        $c = Send-Cmd ("STREAMH264 " + $id)
        Write-Output $c.Reply
        if ($c.Reply -notlike 'OK*') { $c.Client.Close(); break }
        $stream = $c.Stream
        $deadline = (Get-Date).AddSeconds($seconds)
        $records = 0; $keys = 0; $total = 0
        $fs = [System.IO.File]::Open($outfile, [System.IO.FileMode]::Create)
        try {
            while ((Get-Date) -lt $deadline) {
                if ($c.Client.Available -le 0) {
                    if (-not $c.Client.Connected) { break }
                    Start-Sleep -Milliseconds 20
                    continue
                }
                $hdr = Read-Exact $stream 5
                $size = Read-BE32 $hdr 0
                $flags = $hdr[4]
                $payload = Read-Exact $stream ([int]$size)
                if ($flags -band 1) { $keys++ }
                $annexb = Convert-AvccToAnnexB $payload
                $fs.Write($annexb, 0, $annexb.Length)
                $records++; $total += $size
            }
        } finally {
            $fs.Close()
            $c.Client.Close()
        }
        "records=$records keyframes=$keys bytes=$total file=$outfile"
        if ($records -eq 0) { "No frames arrived. Nothing was drawn on display $id, or no app was launched onto it." }
    }
    'frames' {
        if ($Rest.Count -lt 2) { throw "usage: probe.ps1 frames <displayId> <count> [outdir]" }
        $id = $Rest[0]
        $count = [int]$Rest[1]
        $dir = if ($Rest.Count -ge 3) { $Rest[2] } else { "." }
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
        $c = Send-Cmd ("STREAM " + $id + " 15")
        Write-Output $c.Reply
        if ($c.Reply -notlike 'OK*') { $c.Client.Close(); break }
        for ($i = 0; $i -lt $count; $i++) {
            $hdr = Read-Exact $c.Stream 4
            $size = Read-BE32 $hdr 0
            $data = Read-Exact $c.Stream ([int]$size)
            $path = Join-Path $dir ("frame_{0:D2}.jpg" -f $i)
            [System.IO.File]::WriteAllBytes($path, $data)
            "$path $size bytes"
        }
        $c.Client.Close()
    }
    default {
        @"
unknown command: $Command

  ping                 is the helper alive
  info                 sdk, abi, model, encoder, open displays
  selftest             create and release a display, report its flags and the AVC encoder
  create w h dpi       create a display with the JPEG frame path
  createh264 w h dpi   create a display with the H.264 frame path (recommended)
  list                 display ids that exist
  h264 id secs [file]  record frames to an Annex-B .h264 file
  frames id n [dir]    save n JPEG frames
  destroy id           release one display
  reset                release all displays
"@
    }
}
