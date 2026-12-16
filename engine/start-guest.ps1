# start-guest.ps1 - the engine. Starts, stops, inspects and drives the Android guest.
#
# Two ways to use it, same code underneath:
#   1. Double-click style (no switches): prints what it is doing in plain words, as before.
#   2. Called by the DroidDock window: -Check / -Boot / -Stop / -Status / -Open with -Json.
#
# No administrator rights, no installed components, no Hyper-V, no BIOS change.
# Everything it needs is the qemu folder and the .iso, both next to this script's parent.

param(
    [switch]$Check,
    [switch]$Boot,
    [switch]$Stop,
    [switch]$Status,
    [string]$Open = '',
    [string]$Install = '',
    [string]$Package = '',
    [string]$Activity = '',
    [switch]$Json
)

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = Split-Path -Parent $here
$configPath = Join-Path $here 'config.txt'
$pidPath = Join-Path $here 'guest.pid'
$serialLog = Join-Path $here 'serial.log'
$qemuLog = Join-Path $here 'qemu.log'

# ------------------------------------------------------------------ config ---
function Get-Config {
    $cfg = @{ iso = ''; memory = '3072'; cores = '4'; port = '5555'; adb = '' }
    if (Test-Path -LiteralPath $configPath) {
        foreach ($line in Get-Content -LiteralPath $configPath) {
            $t = $line.Trim()
            if ($t -eq '' -or $t.StartsWith('#')) { continue }
            $kv = $t -split '=', 2
            if ($kv.Count -eq 2) { $cfg[$kv[0].Trim().ToLower()] = $kv[1].Trim() }
        }
    }
    return $cfg
}

function Find-Adb {
    param([string]$Configured)
    if ($Configured -ne '') {
        if (Test-Path -LiteralPath $Configured) { return (Resolve-Path -LiteralPath $Configured).Path }
    }
    $candidates = @(
        (Join-Path (Join-Path $root 'platform-tools') 'adb.exe'),
        (Join-Path $root 'adb.exe'),
        (Join-Path (Join-Path $here 'platform-tools') 'adb.exe')
    )
    foreach ($c in $candidates) { if (Test-Path -LiteralPath $c) { return $c } }
    $onPath = Get-Command 'adb.exe' -ErrorAction SilentlyContinue
    if ($onPath) { return $onPath.Source }
    $onPath = Get-Command 'adb' -ErrorAction SilentlyContinue
    if ($onPath) { return $onPath.Source }
    return ''
}

# --------------------------------------------------------------- preflight ---
function Get-Preflight {
    $cfg = Get-Config
    $items = New-Object System.Collections.Generic.List[object]

    $qemuExe = Join-Path (Join-Path $root 'qemu') 'qemu-system-x86_64.exe'
    $shareDir = Join-Path (Join-Path $root 'qemu') 'share'
    $bios = Join-Path $shareDir 'bios-256k.bin'

    if (Test-Path -LiteralPath $qemuExe) {
        $items.Add([pscustomobject]@{ id = 'qemu'; label = 'QEMU'; state = 'ok'
            detail = 'found in the qemu folder'; fix = '' })
    } else {
        $items.Add([pscustomobject]@{ id = 'qemu'; label = 'QEMU'; state = 'missing'
            detail = "not found at $qemuExe"
            fix = 'Press Get the engine in the window: it downloads about 42 MB once and unpacks it here. Or copy a portable QEMU folder in and rename it to qemu.' })
    }
    if (Test-Path -LiteralPath $bios) {
        $items.Add([pscustomobject]@{ id = 'qemushare'; label = 'QEMU firmware files'; state = 'ok'
            detail = 'found in qemu\share'; fix = '' })
    } else {
        $items.Add([pscustomobject]@{ id = 'qemushare'; label = 'QEMU firmware files'; state = 'missing'
            detail = "not found at $bios"
            fix = 'The qemu folder is incomplete. Copy the whole portable folder, including its share folder.' })
    }

    $iso = $cfg['iso']
    if ($iso -ne '' -and -not [System.IO.Path]::IsPathRooted($iso)) { $iso = Join-Path $here $iso }
    if ($iso -ne '' -and (Test-Path -LiteralPath $iso)) {
        $items.Add([pscustomobject]@{ id = 'iso'; label = 'Android image'; state = 'ok'
            detail = (Split-Path -Leaf $iso); fix = '' })
    } else {
        $nearby = @(Get-ChildItem -LiteralPath $root -Filter *.iso -File -ErrorAction SilentlyContinue) + @(Get-ChildItem -LiteralPath $here -Filter *.iso -File -ErrorAction SilentlyContinue)
        if ($nearby.Count -ge 1) {
            $items.Add([pscustomobject]@{ id = 'iso'; label = 'Android image'; state = 'ok'
                detail = ('using ' + $nearby[0].Name); fix = '' })
        } else {
            $items.Add([pscustomobject]@{ id = 'iso'; label = 'Android image'; state = 'missing'
                detail = 'no .iso file next to the app'
                fix = 'Put the Bliss OS .iso in this folder, or write its full path after iso= in engine\config.txt.' })
        }
    }

    $port = 0
    $okPort = [int]::TryParse([string]$cfg['port'], [ref]$port)
    if (-not $okPort -or $port -lt 1024 -or $port -gt 65535) {
        $items.Add([pscustomobject]@{ id = 'port'; label = 'Port'; state = 'missing'
            detail = ("port=" + $cfg['port'] + ' is not a usable port number')
            fix = 'Set port=5555 in engine\config.txt.' })
    } else {
        $items.Add([pscustomobject]@{ id = 'port'; label = 'Port'; state = 'ok'; detail = "$port"; fix = '' })
    }

    $adb = Find-Adb -Configured ([string]$cfg['adb'])
    if ($adb -ne '') {
        $items.Add([pscustomobject]@{ id = 'adb'; label = 'adb'; state = 'ok'; detail = $adb; fix = '' })
    } else {
        $items.Add([pscustomobject]@{ id = 'adb'; label = 'adb'; state = 'warn'
            detail = 'not found, so apps cannot be installed or opened yet'
            fix = 'Download platform-tools-latest-windows.zip from https://dl.google.com/android/repository/platform-tools-latest-windows.zip, unzip it, and put the folder here renamed to platform-tools.' })
    }

    $apks = @(Get-ChildItem -LiteralPath (Join-Path $root 'apks') -Filter *.apk -File -ErrorAction SilentlyContinue)
    if ($apks.Count -gt 0) {
        $items.Add([pscustomobject]@{ id = 'apks'; label = 'Apps'; state = 'ok'
            detail = ("$($apks.Count) app file(s) in apks"); fix = '' })
    } else {
        $items.Add([pscustomobject]@{ id = 'apks'; label = 'Apps'; state = 'warn'
            detail = 'the apks folder is empty'
            fix = 'Put the .apk files you want to open into the apks folder.' })
    }

    $helper = @(Get-ChildItem -LiteralPath $root -Filter 'apkpc-helper*.apk' -File -ErrorAction SilentlyContinue)
    if ($helper.Count -gt 0) {
        $items.Add([pscustomobject]@{ id = 'helper'; label = 'Picture helper'; state = 'ok'; detail = $helper[0].Name; fix = '' })
    } else {
        $items.Add([pscustomobject]@{ id = 'helper'; label = 'Picture helper'; state = 'warn'
            detail = 'not in this folder, so showing an app inside a window is not available yet'
            fix = 'Put apkpc-helper.apk in this folder. Not needed to start Android or open apps in the Android window.' })
    }
    return $items.ToArray()
}

# ----------------------------------------------------------------- process ---
function Get-GuestProcess {
    if (-not (Test-Path -LiteralPath $pidPath)) { return $null }
    $text = (Get-Content -LiteralPath $pidPath -ErrorAction SilentlyContinue | Select-Object -First 1)
    $guestPid = 0
    if (-not [int]::TryParse([string]$text, [ref]$guestPid)) { return $null }
    $p = Get-Process -Id $guestPid -ErrorAction SilentlyContinue
    if ($p) { return $p }
    return $null
}

function Start-GuestProcess {
    $cfg = Get-Config
    $qemuExe = Join-Path (Join-Path $root 'qemu') 'qemu-system-x86_64.exe'
    $share = Join-Path (Join-Path $root 'qemu') 'share'
    $iso = $cfg['iso']
    if ($iso -ne '' -and -not [System.IO.Path]::IsPathRooted($iso)) { $iso = Join-Path $here $iso }
    if (-not (Test-Path -LiteralPath $iso)) {
        $nearby = @(Get-ChildItem -LiteralPath $root -Filter *.iso -File -ErrorAction SilentlyContinue) + @(Get-ChildItem -LiteralPath $here -Filter *.iso -File -ErrorAction SilentlyContinue)
        if ($nearby.Count -ge 1) { $iso = $nearby[0].FullName } else { throw 'No Android image (.iso) was found.' }
    }
    if (Test-Path -LiteralPath $serialLog) { Remove-Item -LiteralPath $serialLog -Force -ErrorAction SilentlyContinue }

    $arguments = @(
        '-name', 'DroidDock guest'
        '-machine', 'q35'
        '-cpu', 'max'
        '-smp', "$($cfg['cores'])"
        '-m', "$($cfg['memory'])"
        '-accel', 'tcg,thread=multi'
        '-device', 'e1000,netdev=n0'
        '-netdev', "user,id=n0,hostfwd=tcp:127.0.0.1:$($cfg['port'])-:$($cfg['port'])"
        '-display', 'sdl'
        '-audiodev', 'none'
        '-rtc', 'base=utc'
        '-L', $share
        '-cdrom', $iso
        '-boot', 'd'
        '-serial', "file:$serialLog"
    )
    $proc = Start-Process -FilePath $qemuExe -ArgumentList $arguments -PassThru -WorkingDirectory $here -WindowStyle Normal
    Set-Content -LiteralPath $pidPath -Value $proc.Id -Encoding ASCII
    return $proc
}

function Invoke-Adb {
    param([string]$Adb, [string]$Port, [string[]]$AdbArgs)
    $all = @('-s', "127.0.0.1:$Port") + $AdbArgs
    $out = & $Adb @all 2>&1
    return ($out | Out-String).Trim()
}

function Connect-Adb {
    param([string]$Adb, [string]$Port)
    [void](& $Adb 'connect' "127.0.0.1:$Port" 2>&1)
    $state = Invoke-Adb -Adb $Adb -Port $Port -AdbArgs @('get-state')
    return ($state -match 'device')
}

# ------------------------------------------------------------------ output ---
function Write-Result {
    param([bool]$Ok, $Data, [string]$Error)
    if ($Json) {
        $payload = @{ ok = $Ok }
        if ($Data -ne $null) {
            if ($Data -is [hashtable]) { foreach ($k in $Data.Keys) { $payload[$k] = $Data[$k] } }
            else { $payload['items'] = $Data }
        }
        if ($Error -ne '') { $payload['error'] = $Error }
        $payload | ConvertTo-Json -Depth 6 -Compress
    } elseif ($Error -ne '') {
        Write-Host ''
        Write-Host "STOPPED: $Error" -ForegroundColor Red
    }
}

# ------------------------------------------------------------------- modes ---
if ($Check) {
    $items = Get-Preflight
    $blocking = 0
    foreach ($i in $items) { if ($i.state -eq 'missing') { $blocking++ } }
    Write-Result -Ok ($blocking -eq 0) -Data $items -Error ''
    exit 0
}

if ($Status) {
    $proc = Get-GuestProcess
    $cfg = Get-Config
    $adb = Find-Adb -Configured ([string]$cfg['adb'])
    $booted = $false
    $stateText = 'not running'
    if ($proc) {
        $stateText = 'running'
        if ($adb -ne '') {
            $state = Invoke-Adb -Adb $adb -Port $cfg['port'] -AdbArgs @('get-state')
            if ($state -match 'device') { $booted = $true; $stateText = 'running and reachable' }
        }
    }
    Write-Result -Ok $true -Data @{ running = [bool]$proc; pid = $(if ($proc) { $proc.Id } else { 0 }); booted = $booted; state = $stateText } -Error ''
    exit 0
}

if ($Stop) {
    $proc = Get-GuestProcess
    if (-not $proc) {
        Write-Result -Ok $true -Data @{ stopped = $false; message = 'Android was not running.' } -Error ''
        exit 0
    }
    try {
        Stop-Process -Id $proc.Id -Force -ErrorAction Stop
        Remove-Item -LiteralPath $pidPath -Force -ErrorAction SilentlyContinue
        Write-Result -Ok $true -Data @{ stopped = $true; message = 'Android was stopped.' } -Error ''
    } catch {
        Write-Result -Ok $false -Data $null -Error ("Could not stop Android: " + $_.Exception.Message)
        exit 1
    }
    exit 0
}

if ($Boot) {
    $items = Get-Preflight
    $blocking = @($items | Where-Object { $_.state -eq 'missing' })
    if ($blocking.Count -gt 0) {
        $msg = ($blocking | ForEach-Object { $_.label + ': ' + $_.detail }) -join '; '
        Write-Result -Ok $false -Data @{ items = $items } -Error ("Cannot start Android yet. " + $msg)
        exit 1
    }
    $existing = Get-GuestProcess
    if ($existing) {
        Write-Result -Ok $true -Data @{ pid = $existing.Id; already = $true; message = 'Android was already running.' } -Error ''
        exit 0
    }
    try {
        $proc = Start-GuestProcess
    } catch {
        Write-Result -Ok $false -Data $null -Error ("Windows would not start QEMU: " + $_.Exception.Message)
        exit 1
    }
    Start-Sleep -Seconds 4
    if ($proc.HasExited) {
        $tail = ''
        if (Test-Path -LiteralPath $serialLog) { $tail = (Get-Content -LiteralPath $serialLog -Tail 5 | Out-String).Trim() }
        Write-Result -Ok $false -Data @{ exitCode = $proc.ExitCode; serialTail = $tail } -Error ("QEMU stopped straight away with code " + $proc.ExitCode + ". " + $tail)
        exit 1
    }
    Write-Result -Ok $true -Data @{ pid = $proc.Id; already = $false; message = 'Android is starting. The first boot takes several minutes.' } -Error ''
    exit 0
}

if ($Install -ne '') {
    $cfg = Get-Config
    $adb = Find-Adb -Configured ([string]$cfg['adb'])
    if ($adb -eq '') {
        Write-Result -Ok $false -Data $null -Error 'adb.exe was not found, so apps cannot be installed yet. See the adb line in the window for where to get it.'
        exit 1
    }
    if (-not (Test-Path -LiteralPath $Install)) {
        Write-Result -Ok $false -Data $null -Error ("The app file is gone: " + $Install)
        exit 1
    }
    $proc = Get-GuestProcess
    if (-not $proc) {
        Write-Result -Ok $false -Data $null -Error 'Android is not running, so nothing can be installed yet. Press Start Android, wait for it to finish booting, then try again.'
        exit 1
    }
    if (-not (Connect-Adb -Adb $adb -Port $cfg['port'])) {
        Write-Result -Ok $false -Data $null -Error ("Android is running but not answering on port " + $cfg['port'] + " yet. On the first boot this can take several minutes.")
        exit 1
    }
    $out = Invoke-Adb -Adb $adb -Port $cfg['port'] -AdbArgs @('install', '-r', $Install)
    if ($out -notmatch 'Success') {
        Write-Result -Ok $false -Data @{ adb = $out } -Error ("Android refused the app file: " + $out)
        exit 1
    }
    Write-Result -Ok $true -Data @{ adb = $out; message = ((Split-Path -Leaf $Install) + ' is installed in Android.') } -Error ''
    exit 0
}

if ($Open -ne '') {
    $cfg = Get-Config
    $adb = Find-Adb -Configured ([string]$cfg['adb'])
    if ($adb -eq '') {
        Write-Result -Ok $false -Data $null -Error 'adb.exe was not found, so apps cannot be opened yet. See the adb line in the window for where to get it.'
        exit 1
    }
    if ($Package -eq '' -or $Activity -eq '') {
        Write-Result -Ok $false -Data $null -Error 'This app file has no package name I could read, so Android cannot be asked to open it.'
        exit 1
    }
    if (-not (Test-Path -LiteralPath $Open)) {
        Write-Result -Ok $false -Data $null -Error ("The app file is gone: " + $Open)
        exit 1
    }
    $proc = Get-GuestProcess
    if (-not $proc) {
        Write-Result -Ok $false -Data $null -Error 'Android is not running. Start it first.'
        exit 1
    }
    if (-not (Connect-Adb -Adb $adb -Port $cfg['port'])) {
        Write-Result -Ok $false -Data $null -Error ("Android is running but not answering on port " + $cfg['port'] + " yet. On the first boot this can take several minutes.")
        exit 1
    }
    $installOut = Invoke-Adb -Adb $adb -Port $cfg['port'] -AdbArgs @('install', '-r', $Open)
    if ($installOut -notmatch 'Success') {
        Write-Result -Ok $false -Data @{ adb = $installOut } -Error ("Android refused the app file: " + $installOut)
        exit 1
    }
    $component = $Package + '/' + $Activity
    $startOut = Invoke-Adb -Adb $adb -Port $cfg['port'] -AdbArgs @('shell', 'am', 'start', '-n', $component)
    if ($startOut -match 'Error') {
        Write-Result -Ok $false -Data @{ adb = $startOut } -Error ("Android would not open the app: " + $startOut)
        exit 1
    }
    Write-Result -Ok $true -Data @{ package = $Package; activity = $Activity; adb = $startOut; message = ($Package + ' is open in the Android window.') } -Error ''
    exit 0
}

# ------------------------------------------------- plain double-click mode ---
$cfg = Get-Config
Write-Host "Starting Android in software emulation."
Write-Host "  image : $($cfg['iso'])"
Write-Host "  memory: $($cfg['memory']) MB"
Write-Host "  cores : $($cfg['cores'])"
Write-Host "  adb   : 127.0.0.1:$($cfg['port'])"
Write-Host ""
Write-Host "A black window opens, then the Bliss logo, then Android. On a modern PC this"
Write-Host "takes roughly 3 to 10 minutes with no acceleration. Do not close the window."
Write-Host ""

$items = Get-Preflight
$blocking = @($items | Where-Object { $_.state -eq 'missing' })
if ($blocking.Count -gt 0) {
    foreach ($b in $blocking) {
        Write-Host ''
        Write-Host ("STOPPED: " + $b.label + ' - ' + $b.detail) -ForegroundColor Red
        if ($b.fix -ne '') { Write-Host $b.fix }
    }
    exit 1
}
foreach ($w in @($items | Where-Object { $_.state -eq 'warn' })) {
    Write-Host ("note: " + $w.label + ' - ' + $w.detail)
}

try {
    $proc = Start-GuestProcess
} catch {
    Write-Host ''
    Write-Host "STOPPED: Windows would not start QEMU." -ForegroundColor Red
    Write-Host $_.Exception.Message
    Write-Host ''
    Write-Host "The usual causes, in order:"
    Write-Host "  1. Windows blocked the program. If a blue 'Windows protected your PC' box appears,"
    Write-Host "     click More info, then Run anyway."
    Write-Host "  2. A file is missing from the qemu folder."
    Write-Host "  3. Your antivirus quarantined qemu-system-x86_64.exe."
    exit 1
}
Start-Sleep -Seconds 5
if ($proc.HasExited) {
    Write-Host "QEMU exited immediately with code $($proc.ExitCode)." -ForegroundColor Red
    if (Test-Path -LiteralPath $serialLog) {
        Write-Host "Last lines of serial.log:"
        Get-Content -LiteralPath $serialLog -Tail 15
    } else {
        Write-Host "No serial.log was written, so QEMU failed before the guest started."
    }
    exit 1
}
Write-Host "QEMU is running (process $($proc.Id))."
Write-Host ""
Write-Host "When Android has finished booting, connect adb from another window:"
Write-Host "  adb connect 127.0.0.1:$($cfg['port'])"
Write-Host "  adb devices"
