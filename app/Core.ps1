# DroidDock - logic only. No window code lives here, so every function below can be
# tested without a display (that is what tests/Test-Core.ps1 does).
#
# Windows PowerShell 5.1 compatible on purpose: no null-coalescing operator, no ternary,

$script:ScriptRoot = Split-Path -Parent $MyInvocation.MyCommand.Path

# ---------------------------------------------------------------- branding ---
function Get-Branding {
    param([Parameter(Mandatory = $true)][string]$Root)
    $p = Join-Path $Root 'branding.ps1'
    if (Test-Path -LiteralPath $p) {
        $b = & $p
        if ($b -is [hashtable] -and $b['Name']) { return $b }
    }
    return @{ Name = 'DroidDock'; Tagline = ''; Version = '0.0.0' }
}

# ------------------------------------------------------------------ engine ---
function Get-EnginePath {
    param([Parameter(Mandatory = $true)][string]$Root)
    return (Join-Path (Join-Path $Root 'engine') 'start-guest.ps1')
}

function Get-PowerShellHost {
    # The app runs on Windows PowerShell 5.1. The tests run on pwsh from Linux, so the
    # host can be overridden with an environment variable.
    if ($env:DROIDDOCK_POWERSHELL) { return $env:DROIDDOCK_POWERSHELL }
    return 'powershell.exe'
}

function Invoke-Engine {
    # Calls start-guest.ps1 with -Json and returns a hashtable:
    #   Ok       - the engine answered with parseable JSON and ok=true
    #   Data     - the parsed object, or $null
    #   Error    - a sentence for the user, or ''
    #   ExitCode - the process exit code
    #   Raw      - stdout+stderr, for the log pane
    param(
        [Parameter(Mandatory = $true)][string]$Root,
        [string[]]$Arguments = @(),
        [int]$TimeoutSec = 300
    )
    $engine = Get-EnginePath -Root $Root
    $result = @{ Ok = $false; Data = $null; Error = ''; ExitCode = -1; Raw = '' }

    if (-not (Test-Path -LiteralPath $engine)) {
        $result.Error = "The engine file is missing: $engine"
        return $result
    }

    $exe = Get-PowerShellHost
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $exe
    # Every engine call asks for machine-readable output, so the window never parses prose.
    $psi.Arguments = '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' + $engine + '" ' + ($Arguments -join ' ') + ' -Json'
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.WorkingDirectory = $Root

    $proc = New-Object System.Diagnostics.Process
    $proc.StartInfo = $psi
    try {
        [void]$proc.Start()
    } catch {
        $result.Error = "Windows would not start PowerShell: " + $_.Exception.Message
        return $result
    }
    $outTask = $proc.StandardOutput.ReadToEndAsync()
    $errTask = $proc.StandardError.ReadToEndAsync()
    if (-not $proc.WaitForExit($TimeoutSec * 1000)) {
        try { $proc.Kill() } catch { }
        $result.Error = "The engine did not answer within $TimeoutSec seconds."
        return $result
    }
    $out = $outTask.Result
    $err = $errTask.Result
    $result.ExitCode = $proc.ExitCode
    $result.Raw = ($out + $err).Trim()

    $parsed = $null
    foreach ($line in ($out -split "`r?`n")) {
        $t = $line.Trim()
        if ($t.StartsWith('{')) {
            try { $parsed = $t | ConvertFrom-Json } catch { $parsed = $null }
            if ($parsed) { break }
        }
    }
    if ($null -eq $parsed) {
        if ($result.Raw -ne '') {
            $result.Error = 'The engine gave an answer I could not read: ' + $result.Raw
        } else {
            $result.Error = "The engine stopped without saying anything (exit code $($proc.ExitCode))."
        }
        return $result
    }
    $result.Data = $parsed
    if ($parsed.PSObject.Properties['ok'] -and $parsed.ok) {
        $result.Ok = $true
    } else {
        if ($parsed.PSObject.Properties['error'] -and $parsed.error) {
            $result.Error = [string]$parsed.error
        } else {
            $result.Error = 'The engine reported a problem without saying what it was.'
        }
    }
    return $result
}

function Get-Preflight {
    param([Parameter(Mandatory = $true)][string]$Root)
    $r = Invoke-Engine -Root $Root -Arguments @('-Check') -TimeoutSec 60
    # A failed check still carries the item list, which is the useful part: show it.
    if ($r.Data -and $r.Data.PSObject.Properties['items']) {
        return @($r.Data.items)
    }
    # One synthetic item so the window always has something specific to show.
    $detail = $r.Error
    if ($detail -eq '') { $detail = 'The check did not answer.' }
    return @([pscustomobject]@{
        id = 'engine'; label = 'The engine check'
        state = 'missing'; detail = $detail
        fix = 'The engine file is engine\start-guest.ps1. If it is not there, the app folder was not copied whole.'
    })
}

function Test-ReadyToBoot {
    param([object[]]$Items)
    foreach ($i in $Items) {
        if ($i.id -eq 'qemu' -or $i.id -eq 'iso' -or $i.id -eq 'qemushare') {
            if ($i.state -ne 'ok') { return $false }
        }
    }
    return $true
}

# ------------------------------------------------------------- apk reading ---
function Read-LeU16 { param([byte[]]$B, [int]$O) return ([int]$B[$O] -bor ([int]$B[$O + 1] -shl 8)) }
function Read-LeU32 {
    param([byte[]]$B, [int]$O)
    return ([uint32]$B[$O] -bor ([uint32]$B[$O + 1] -shl 8) -bor ([uint32]$B[$O + 2] -shl 16) -bor ([uint32]$B[$O + 3] -shl 24))
}

function Read-StringPool {
    # Decodes an Android binary-XML string pool chunk into an array of strings.
    param([byte[]]$B, [int]$Start)
    $chunkSize = Read-LeU32 $B ($Start + 4)
    $count = Read-LeU32 $B ($Start + 8)
    $flags = Read-LeU32 $B ($Start + 16)
    $stringsStart = Read-LeU32 $B ($Start + 20)
    $utf8 = (($flags -band 0x100) -ne 0)
    $out = New-Object System.Collections.Generic.List[string]
    for ($i = 0; $i -lt $count; $i++) {
        $off = Read-LeU32 $B ($Start + 28 + ($i * 4))
        $p = $Start + $stringsStart + $off
        if ($utf8) {
            # two lengths: characters, then bytes; each is 1 or 2 bytes
            $b0 = [int]$B[$p]
            if (($b0 -band 0x80) -ne 0) { $p += 2 } else { $p += 1 }
            $b1 = [int]$B[$p]
            if (($b1 -band 0x80) -ne 0) {
                $len = (($b1 -band 0x7F) -shl 8) -bor [int]$B[$p + 1]
                $p += 2
            } else {
                $len = $b1
                $p += 1
            }
            if ($len -lt 0 -or ($p + $len) -gt $B.Length) { $out.Add(''); continue }
            $out.Add([System.Text.Encoding]::UTF8.GetString($B, $p, $len))
        } else {
            # UTF-16 length is a 16-bit word; a set high bit means two words follow.
            $w = [int]$B[$p] -bor ([int]$B[$p + 1] -shl 8)
            if (($w -band 0x8000) -ne 0) {
                $len = (($w -band 0x7FFF) -shl 16) -bor ([int]$B[$p + 2] -bor ([int]$B[$p + 3] -shl 8))
                $p += 4
            } else {
                $len = $w
                $p += 2
            }
            if ($len -lt 0 -or ($p + ($len * 2)) -gt $B.Length) { $out.Add(''); continue }
            $out.Add([System.Text.Encoding]::Unicode.GetString($B, $p, $len * 2))
        }
    }
    return $out.ToArray()
}

function Get-ApkManifest {
    # Reads package, versionName, versionCode, minSdk and the launcher activity out of an
    # APK without unzipping it by hand. Returns $null when the file is not readable as an APK.
    param([Parameter(Mandatory = $true)][string]$Path)
    try {
        Add-Type -AssemblyName System.IO.Compression.FileSystem -ErrorAction Stop
        $zip = [System.IO.Compression.ZipFile]::OpenRead($Path)
        try {
            $entry = $null
            foreach ($e in $zip.Entries) {
                if ($e.FullName -eq 'AndroidManifest.xml') { $entry = $e; break }
            }
            if (-not $entry) { return $null }
            $ms = New-Object System.IO.MemoryStream
            $s = $entry.Open()
            try { $s.CopyTo($ms) } finally { $s.Dispose() }
            $b = $ms.ToArray()
        } finally {
            $zip.Dispose()
        }
    } catch {
        return $null
    }
    if ($b.Length -lt 8) { return $null }
    if ((Read-LeU16 $b 0) -ne 0x0003) { return $null }   # not binary XML

    $info = @{
        Package = ''; VersionName = ''; VersionCode = 0
        MinSdk = 0; TargetSdk = 0; LaunchActivity = ''; Label = ''
    }
    $strings = @()
    $pos = Read-LeU16 $b 2
    $stack = New-Object System.Collections.Generic.List[string]
    $actName = ''
    $actMain = $false
    $actLaunch = $false

    while ($pos + 8 -le $b.Length) {
        $type = Read-LeU16 $b $pos
        $headerSize = Read-LeU16 $b ($pos + 2)
        $size = Read-LeU32 $b ($pos + 4)
        if ($size -le 0 -or ($pos + $size) -gt $b.Length) { break }

        if ($type -eq 0x0001) {
            $strings = Read-StringPool $b $pos
        } elseif ($type -eq 0x0102) {
            $nameIdx = Read-LeU32 $b ($pos + 20)
            $attrStart = Read-LeU16 $b ($pos + 24)
            $attrSize = Read-LeU16 $b ($pos + 26)
            $attrCount = Read-LeU16 $b ($pos + 28)
            $elName = ''
            if ($nameIdx -lt $strings.Count) { $elName = $strings[$nameIdx] }
            $attrs = @{}
            for ($a = 0; $a -lt $attrCount; $a++) {
                $ao = $pos + 16 + $attrStart + ($a * $attrSize)
                if (($ao + 20) -gt $b.Length) { break }
                $anIdx = Read-LeU32 $b ($ao + 4)
                $rawIdx = Read-LeU32 $b ($ao + 8)
                $dataType = [int]$b[$ao + 15]
                $data = Read-LeU32 $b ($ao + 16)
                if ($anIdx -ge $strings.Count) { continue }
                $an = $strings[$anIdx]
                $val = ''
                if ($dataType -eq 0x03) {
                    if ($data -lt $strings.Count) { $val = $strings[$data] }
                } elseif ($rawIdx -ne 0xFFFFFFFF -and $rawIdx -lt $strings.Count) {
                    $val = $strings[$rawIdx]
                } else {
                    $val = [string]$data
                }
                $attrs[$an] = $val
            }

            if ($elName -eq 'manifest') {
                if ($attrs.ContainsKey('package')) { $info.Package = $attrs['package'] }
                if ($attrs.ContainsKey('versionName')) { $info.VersionName = $attrs['versionName'] }
                if ($attrs.ContainsKey('versionCode')) {
                    $n = 0
                    if ([int]::TryParse($attrs['versionCode'], [ref]$n)) { $info.VersionCode = $n }
                }
            } elseif ($elName -eq 'uses-sdk') {
                if ($attrs.ContainsKey('minSdkVersion')) {
                    $n = 0
                    if ([int]::TryParse($attrs['minSdkVersion'], [ref]$n)) { $info.MinSdk = $n }
                }
                if ($attrs.ContainsKey('targetSdkVersion')) {
                    $n = 0
                    if ([int]::TryParse($attrs['targetSdkVersion'], [ref]$n)) { $info.TargetSdk = $n }
                }
            } elseif ($elName -eq 'application') {
                if ($attrs.ContainsKey('label')) { $info.Label = $attrs['label'] }
            } elseif ($elName -eq 'activity' -or $elName -eq 'activity-alias') {
                $actName = ''
                if ($attrs.ContainsKey('name')) { $actName = $attrs['name'] }
                $actMain = $false
                $actLaunch = $false
            } elseif ($elName -eq 'action') {
                if ($attrs.ContainsKey('name') -and $attrs['name'] -eq 'android.intent.action.MAIN') { $actMain = $true }
            } elseif ($elName -eq 'category') {
                if ($attrs.ContainsKey('name') -and $attrs['name'] -eq 'android.intent.category.LAUNCHER') { $actLaunch = $true }
            }
            $stack.Add($elName)
        } elseif ($type -eq 0x0103) {
            if ($stack.Count -gt 0) {
                $closed = $stack[$stack.Count - 1]
                $stack.RemoveAt($stack.Count - 1)
                if (($closed -eq 'activity' -or $closed -eq 'activity-alias') -and $actMain -and $actLaunch) {
                    if ($info.LaunchActivity -eq '' -and $actName -ne '') { $info.LaunchActivity = $actName }
                }
            }
        }
        $pos += $size
    }

    # A relative activity name ("\.MainActivity") means "package.MainActivity".
    if ($info.LaunchActivity -ne '' -and $info.LaunchActivity.StartsWith('.')) {
        $info.LaunchActivity = $info.Package + $info.LaunchActivity
    }
    if ($info.Package -eq '' -and $info.LaunchActivity -eq '') { return $null }
    return [pscustomobject]$info
}

function Get-AppList {
    # Every .apk in the apks folder, with the package name read out of the file when possible.
    param([Parameter(Mandatory = $true)][string]$Root)
    $dir = Join-Path $Root 'apks'
    $apps = New-Object System.Collections.Generic.List[object]
    if (-not (Test-Path -LiteralPath $dir)) { return @() }
    $files = @(Get-ChildItem -LiteralPath $dir -Filter *.apk -File -ErrorAction SilentlyContinue | Sort-Object Name)
    foreach ($f in $files) {
        $m = Get-ApkManifest -Path $f.FullName
        $label = [System.IO.Path]::GetFileNameWithoutExtension($f.Name)
        $pkg = ''
        $activity = ''
        $minSdk = 0
        $note = ''
        if ($m) {
            $pkg = $m.Package
            $activity = $m.LaunchActivity
            $minSdk = $m.MinSdk
            if ($m.Label -ne '' -and $m.Label -notmatch '^@') { $label = $m.Label }
            if ($activity -eq '') { $note = 'This file has no launcher screen, so Android cannot open it on its own.' }
        } else {
            $note = 'I could not read this file as an Android app.'
        }
        $apps.Add([pscustomobject]@{
            Label    = $label
            Package  = $pkg
            Activity = $activity
            MinSdk   = $minSdk
            File     = $f.FullName
            FileName = $f.Name
            SizeMb   = [math]::Round($f.Length / 1MB, 1)
            Note     = $note
            CanOpen  = ($pkg -ne '' -and $activity -ne '')
        })
    }
    return $apps.ToArray()
}

# ------------------------------------------------------------------ display ---
function Format-Size {
    param([double]$Mb)
    if ($Mb -ge 1024) { return ('{0:N1} GB' -f ($Mb / 1024)) }
    return ('{0:N0} MB' -f $Mb)
}

function Get-ProblemLines {
    # Turns preflight items into sentences for the window, most important first.
    param([object[]]$Items)
    $lines = New-Object System.Collections.Generic.List[string]
    $order = @('qemu', 'qemushare', 'iso', 'port', 'helper', 'adb', 'apks', 'engine')
    foreach ($id in $order) {
        foreach ($i in $Items) {
            if ($i.id -ne $id) { continue }
            if ($i.state -eq 'ok') { continue }
            $lines.Add(('{0}: {1}' -f $i.label, $i.detail))
            if ($i.PSObject.Properties['fix'] -and $i.fix) { $lines.Add('   ' + $i.fix) }
        }
    }
    foreach ($i in $Items) {
        if ($order -notcontains $i.id -and $i.state -ne 'ok') {
            $lines.Add(('{0}: {1}' -f $i.label, $i.detail))
            if ($i.PSObject.Properties['fix'] -and $i.fix) { $lines.Add('   ' + $i.fix) }
        }
    }
    return $lines.ToArray()
}

# ------------------------------------------------------------ engine download ---
function Get-EngineSource {
    # Reads engine\source.json: which archives to fetch, where from, and what they must weigh.
    param([Parameter(Mandatory = $true)][string]$Root)
    $empty = [pscustomobject]@{ version = ''; source_url = ''; source_offer = ''; parts = @() }
    $p = Join-Path (Join-Path $Root 'engine') 'source.json'
    if (-not (Test-Path -LiteralPath $p)) { return $empty }
    try {
        $obj = Get-Content -LiteralPath $p -Raw | ConvertFrom-Json
    } catch {
        return $empty
    }
    if (-not $obj.PSObject.Properties['parts']) { return $empty }
    return $obj
}

function Get-EngineState {
    param([Parameter(Mandatory = $true)][string]$Root)
    $exe = Join-Path (Join-Path $Root 'qemu') 'qemu-system-x86_64.exe'
    if (Test-Path -LiteralPath $exe) { return 'ready' }
    $dir = Join-Path $Root 'qemu'
    if (Test-Path -LiteralPath $dir) { return 'partial' }
    return 'missing'
}

function ConvertTo-DownloadMessage {
    # Turns a network exception into a sentence that says what to do next.
    param($Exception)
    $code = ''
    try { if ($Exception.Response) { $code = [int]$Exception.Response.StatusCode } } catch { }
    if ($code -eq 404) {
        return 'The download address no longer has the file (404). The release it points at may have been replaced.'
    }
    $status = ''
    try { $status = [string]$Exception.Status } catch { }
    if ($status -match 'NameResolution|ProxyNameResolution') {
        return 'This PC could not look up the download address. A company network or a firewall is the usual cause. Ask for the two engine-part files instead and put them next to the app.'
    }
    if ($status -match 'ConnectFailure|ProxyConnect|Timeout|TrustFailure|SecureChannel') {
        return 'This PC could not open a connection to the download address. A company network, a proxy or a firewall is the usual cause. Ask for the two engine-part files instead and put them next to the app.'
    }
    return ('The download failed: ' + $Exception.Message)
}

function Invoke-Download {
    param(
        [Parameter(Mandatory = $true)][string]$Url,
        [Parameter(Mandatory = $true)][string]$Dest,
        [scriptblock]$Progress,
        [string]$Label = 'Downloading',
        [int64]$DoneBytes = 0,
        [int64]$TotalBytes = 0
    )
    try {
        $req = [System.Net.HttpWebRequest]::Create($Url)
    } catch {
        throw ('That download address is not usable: ' + $Url)
    }
    $req.UserAgent = 'DroidDock/1.0'
    $req.Timeout = 30000
    $req.ReadWriteTimeout = 60000
    try {
        $resp = $req.GetResponse()
    } catch [System.Net.WebException] {
        throw (ConvertTo-DownloadMessage -Exception $_.Exception)
    }
    try {
        $in = $resp.GetResponseStream()
        $out = [System.IO.File]::Create($Dest)
        $buf = New-Object byte[] 131072
        $got = 0
        try {
            while ($true) {
                $n = $in.Read($buf, 0, $buf.Length)
                if ($n -le 0) { break }
                $out.Write($buf, 0, $n)
                $got += $n
                if ($Progress -and $TotalBytes -gt 0) {
                    $pct = [int](100.0 * ($DoneBytes + $got) / [double]$TotalBytes)
                    & $Progress ($Label + ' ' + $pct + '%')
                }
            }
        } finally {
            $out.Close(); $in.Close(); $resp.Close()
        }
    } catch {
        throw ('The download stopped part way: ' + $_.Exception.Message)
    }
    return $got
}

function Install-Engine {
    # Fetches every part, checks each one against its recorded SHA-256, unpacks it, and stops
    # at the first thing that is wrong. Nothing is unpacked from a part that fails its check.
    param(
        [Parameter(Mandatory = $true)][string]$Root,
        [string]$BaseUrl = '',
        [scriptblock]$Progress
    )
    $src = Get-EngineSource -Root $Root
    $parts = @($src.parts)
    if ($parts.Count -eq 0) { throw 'engine\source.json has no download addresses in it.' }

    try {
        $current = [System.Net.ServicePointManager]::SecurityProtocol
        [System.Net.ServicePointManager]::SecurityProtocol = $current -bor [System.Net.SecurityProtocolType]::Tls12
    } catch { }

    $total = [int64]0
    foreach ($p in $parts) { $total += [int64]$p.bytes }

    $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ('droiddock-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Path $tmp -Force | Out-Null
    $done = [int64]0
    $staged = New-Object System.Collections.ArrayList
    try {
        # First fetch and check every part. Nothing is unpacked until all of them are good,
        # so a failure half way leaves the folder exactly as it was.
        $localDir = Join-Path $Root 'engine-parts'
        foreach ($p in $parts) {
            $dest = Join-Path $tmp ([string]$p.name)
            $beside = Join-Path $localDir ([string]$p.name)
            if (Test-Path -LiteralPath $beside) {
                # The repository download already contains the parts, so nothing is fetched.
                if ($Progress) { & $Progress ('Using ' + $p.name + ' from the app folder') }
                Copy-Item -LiteralPath $beside -Destination $dest -Force
            } else {
                $url = [string]$p.url
                if ($BaseUrl -ne '') { $url = $BaseUrl.TrimEnd('/') + '/' + [string]$p.name }
                if ($Progress) { & $Progress ('Downloading ' + $p.name) }
                [void](Invoke-Download -Url $url -Dest $dest -Progress $Progress -Label ('Downloading ' + $p.name) -DoneBytes $done -TotalBytes $total)
            }

            if ($Progress) { & $Progress ('Checking ' + $p.name) }
            $hash = (Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash.ToLower()
            if ($hash -ne ([string]$p.sha256).ToLower()) {
                throw ('The download arrived damaged: ' + $p.name + ' does not match its checksum, so nothing was unpacked. Try again, or ask for the file itself.')
            }
            [void]$staged.Add(@{ Name = [string]$p.name; Path = $dest })
            $done += [int64]$p.bytes
        }

        foreach ($st in $staged) {
            if ($Progress) { & $Progress ('Unpacking ' + $st.Name) }
            Expand-Archive -LiteralPath $st.Path -DestinationPath $Root -Force
            Remove-Item -LiteralPath $st.Path -Force -ErrorAction SilentlyContinue
        }
    } finally {
        Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
    }

    $exe = Join-Path (Join-Path $Root 'qemu') 'qemu-system-x86_64.exe'
    if (-not (Test-Path -LiteralPath $exe)) {
        throw 'The files unpacked but the emulator is not where it should be, so the archive contents are not what this version of the app expects.'
    }
    Set-Content -LiteralPath (Join-Path (Join-Path $Root 'qemu') '.installed') -Value ([string]$src.version) -Encoding ASCII
    if ($Progress) { & $Progress 'The engine is ready.' }
    return $true
}

function Get-StatusLine {
    param([object[]]$Items, [int]$AppCount)
    $bad = 0
    foreach ($i in $Items) { if ($i.state -ne 'ok') { $bad++ } }
    if ($bad -eq 0) {
        return ("Ready. {0} app(s) in the folder, nothing missing." -f $AppCount)
    }
    return ("{0} thing(s) to sort out before Android can start. {1} app(s) in the folder." -f $bad, $AppCount)
}
