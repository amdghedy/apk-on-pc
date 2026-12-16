# Tests for the DroidDock app. Run on any machine with PowerShell (Linux pwsh is enough):
#   pwsh -NoProfile -File tests/Test-Core.ps1
# Nothing here needs Windows, and nothing here needs a display.
param([string]$ProductRoot = '', [string]$PartServerUrl = '', [string]$BadPartServerUrl = '', [string]$PartsDir = '')

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
if ($ProductRoot -eq '') { $ProductRoot = Split-Path -Parent $here }

$script:Pass = 0
$script:Fail = 0
function Check {
    param([string]$Name, [bool]$Condition, [string]$Detail = '')
    if ($Condition) {
        $script:Pass++
        Write-Host ("  ok   " + $Name)
    } else {
        $script:Fail++
        Write-Host ("  FAIL " + $Name) -ForegroundColor Red
        if ($Detail -ne '') { Write-Host ("       " + $Detail) -ForegroundColor Red }
    }
}

. (Join-Path (Join-Path $ProductRoot 'app') 'Core.ps1')

# The engine is started through PowerShell; on a non-Windows test box point it at pwsh.
if (-not $env:DROIDDOCK_POWERSHELL) {
    $candidate = (Get-Process -Id $PID).Path
    if ($candidate) { $env:DROIDDOCK_POWERSHELL = $candidate }
}

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ('droiddock-test-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $tmp -Force | Out-Null

function New-FakeProduct {
    param([string]$Dir, [switch]$WithQemu, [switch]$WithIso)
    New-Item -ItemType Directory -Path (Join-Path $Dir 'engine') -Force | Out-Null
    New-Item -ItemType Directory -Path (Join-Path $Dir 'app') -Force | Out-Null
    New-Item -ItemType Directory -Path (Join-Path $Dir 'apks') -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path (Join-Path $ProductRoot 'engine') 'start-guest.ps1') -Destination (Join-Path (Join-Path $Dir 'engine') 'start-guest.ps1')
    Copy-Item -LiteralPath (Join-Path (Join-Path $ProductRoot 'engine') 'config.txt') -Destination (Join-Path (Join-Path $Dir 'engine') 'config.txt')
    Copy-Item -LiteralPath (Join-Path (Join-Path $ProductRoot 'engine') 'source.json') -Destination (Join-Path (Join-Path $Dir 'engine') 'source.json')
    Copy-Item -LiteralPath (Join-Path (Join-Path $ProductRoot 'app') 'Core.ps1') -Destination (Join-Path (Join-Path $Dir 'app') 'Core.ps1')
    Copy-Item -LiteralPath (Join-Path $ProductRoot 'branding.ps1') -Destination (Join-Path $Dir 'branding.ps1')
    if ($WithQemu) {
        New-Item -ItemType Directory -Path (Join-Path (Join-Path $Dir 'qemu') 'share') -Force | Out-Null
        Set-Content -LiteralPath (Join-Path (Join-Path $Dir 'qemu') 'qemu-system-x86_64.exe') -Value 'stub'
        Set-Content -LiteralPath (Join-Path (Join-Path (Join-Path $Dir 'qemu') 'share') 'bios-256k.bin') -Value 'stub'
    }
    if ($WithIso) { Set-Content -LiteralPath (Join-Path $Dir 'test.iso') -Value 'stub' }
    return $Dir
}

Write-Host 'branding'
$brand = Get-Branding -Root $ProductRoot
Check 'branding has a name' ([bool]$brand['Name']) ('got: ' + ($brand | Out-String))
Check 'branding has a version' ([bool]$brand['Version'])
Check 'branding name is one word' ($brand['Name'] -notmatch '\s')

Write-Host 'reading an APK'
$apk = Join-Path (Join-Path (Join-Path $ProductRoot '..') 'apkpc-helper') 'apkpc-helper.apk'
if (-not (Test-Path -LiteralPath $apk)) { $apk = '/downloads/apkpc-helper/apkpc-helper.apk' }
$m = Get-ApkManifest -Path $apk
Check 'manifest parsed' ($null -ne $m)
if ($m) {
    Check 'package name' ($m.Package -eq 'com.runapkapponpc.helper') ('got: ' + $m.Package)
    Check 'version name' ($m.VersionName -eq '0.2.0') ('got: ' + $m.VersionName)
    Check 'version code' ($m.VersionCode -eq 2) ('got: ' + $m.VersionCode)
    Check 'min sdk' ($m.MinSdk -eq 30) ('got: ' + $m.MinSdk)
    Check 'launcher activity is fully qualified' ($m.LaunchActivity -eq 'com.runapkapponpc.helper.MainActivity') ('got: ' + $m.LaunchActivity)
    Check 'app label read' ($m.Label -eq 'APKPC Helper') ('got: ' + $m.Label)
}
$junk = Join-Path $tmp 'junk.apk'
Set-Content -LiteralPath $junk -Value 'this is not a zip file'
Check 'a non-apk returns null' ($null -eq (Get-ApkManifest -Path $junk))

Write-Host 'the app list'
$p1 = New-FakeProduct -Dir (Join-Path $tmp 'list1')
Copy-Item -LiteralPath $apk -Destination (Join-Path (Join-Path $p1 'apks') 'Something Else.apk')
Copy-Item -LiteralPath $junk -Destination (Join-Path (Join-Path $p1 'apks') 'broken.apk')
$apps = @(Get-AppList -Root $p1)
Check 'two files listed' ($apps.Count -eq 2) ('got: ' + $apps.Count)
$good = $apps | Where-Object { $_.FileName -eq 'Something Else.apk' }
$bad = $apps | Where-Object { $_.FileName -eq 'broken.apk' }
Check 'real apk can be opened' ($good.CanOpen -eq $true)
Check 'real apk label comes from the manifest' ($good.Label -eq 'APKPC Helper') ('got: ' + $good.Label)
Check 'broken apk cannot be opened' ($bad.CanOpen -eq $false)
Check 'broken apk says why' ($bad.Note -ne '') ('note was empty')
Check 'empty folder gives an empty list' (@(Get-AppList -Root (Join-Path $tmp 'nowhere')).Count -eq 0)

Write-Host 'calling the engine'
$p2 = New-FakeProduct -Dir (Join-Path $tmp 'engine-missing')
Remove-Item -LiteralPath (Join-Path (Join-Path $p2 'engine') 'start-guest.ps1')
$r = Invoke-Engine -Root $p2 -Arguments @('-Check') -TimeoutSec 30
Check 'missing engine is reported' ($r.Ok -eq $false)
Check 'missing engine names the path' ($r.Error -like '*start-guest.ps1*') ('got: ' + $r.Error)

$p3 = New-FakeProduct -Dir (Join-Path $tmp 'engine-garbage')
Set-Content -LiteralPath (Join-Path (Join-Path $p3 'engine') 'start-guest.ps1') -Value 'Write-Output "this is not json"'
$r = Invoke-Engine -Root $p3 -Arguments @('-Check') -TimeoutSec 30
Check 'unreadable engine answer is reported' ($r.Ok -eq $false)
Check 'unreadable answer quotes what came back' ($r.Error -like '*could not read*') ('got: ' + $r.Error)

$p4 = New-FakeProduct -Dir (Join-Path $tmp 'engine-silent')
Set-Content -LiteralPath (Join-Path (Join-Path $p4 'engine') 'start-guest.ps1') -Value 'exit 3'
$r = Invoke-Engine -Root $p4 -Arguments @('-Check') -TimeoutSec 30
Check 'silent engine failure is reported' ($r.Ok -eq $false)
Check 'silent failure mentions the exit code' ($r.Error -like '*exit code 3*') ('got: ' + $r.Error)

Write-Host 'the real engine, without a guest'
$p5 = New-FakeProduct -Dir (Join-Path $tmp 'ready') -WithQemu -WithIso
$items = @(Get-Preflight -Root $p5)
Check 'preflight returns items' ($items.Count -ge 5) ('got: ' + $items.Count)
$qemuItem = $items | Where-Object { $_.id -eq 'qemu' }
$isoItem = $items | Where-Object { $_.id -eq 'iso' }
Check 'qemu seen as present' ($qemuItem.state -eq 'ok') ('got: ' + $qemuItem.state)
Check 'image seen as present' ($isoItem.state -eq 'ok') ('got: ' + $isoItem.state)
Check 'ready to boot' ((Test-ReadyToBoot -Items $items) -eq $true)

$p6 = New-FakeProduct -Dir (Join-Path $tmp 'noiso') -WithQemu
$items6 = @(Get-Preflight -Root $p6)
$iso6 = $items6 | Where-Object { $_.id -eq 'iso' }
Check 'missing image is caught' ($iso6.state -eq 'missing') ('got: ' + $iso6.state)
Check 'missing image has a fix line' ($iso6.fix -ne '')
Check 'not ready to boot' ((Test-ReadyToBoot -Items $items6) -eq $false)

$r = Invoke-Engine -Root $p6 -Arguments @('-Boot') -TimeoutSec 60
Check 'boot refuses without an image' ($r.Ok -eq $false)
Check 'boot refusal names the image' ($r.Error -like '*image*') ('got: ' + $r.Error)

$r = Invoke-Engine -Root $p6 -Arguments @('-Status') -TimeoutSec 30
Check 'status answers without a guest' ($r.Ok -eq $true)
Check 'status says not running' ($r.Data.running -eq $false)

Write-Host 'what the window shows'
$lines = @(Get-ProblemLines -Items $items6)
Check 'problem lines are produced' ($lines.Count -ge 2) ('got: ' + $lines.Count)
Check 'the image problem comes first' ($lines[0] -like 'Android image:*') ('got: ' + $lines[0])
$ready = @(Get-ProblemLines -Items $items)
Check 'a ready folder has only warnings or nothing' (($ready | Where-Object { $_ -like 'QEMU:*' -or $_ -like 'Android image:*' }).Count -eq 0) ('got: ' + ($ready -join ' | '))
Check 'status line counts what is wrong' ((Get-StatusLine -Items $items6 -AppCount 3) -like '*3 app*') ('got: ' + (Get-StatusLine -Items $items6 -AppCount 3))
Check 'size formatting' ((Format-Size -Mb 1536) -eq '1.5 GB') ('got: ' + (Format-Size -Mb 1536))

Write-Host 'the download address'
$src = Get-EngineSource -Root $ProductRoot
Check 'source.json lists parts' (@($src.parts).Count -ge 2) ('got: ' + @($src.parts).Count)
Check 'every part has a url and a hash' (
    (@($src.parts) | Where-Object { $_.url -eq '' -or $_.sha256 -eq '' -or $_.bytes -eq 0 }).Count -eq 0)
Check 'the licence offer is recorded' ($src.source_offer -ne '')
Check 'a missing engine folder reads as missing' ((Get-EngineState -Root (Join-Path $tmp 'nowhere')) -eq 'missing')

Write-Host 'fetching the engine over the network'
if ($PartServerUrl -ne '') {
    $p7 = New-FakeProduct -Dir (Join-Path $tmp 'fetch')
    $msgs = New-Object System.Collections.ArrayList
    $cb = { param($m) [void]$msgs.Add([string]$m) }
    $ok = Install-Engine -Root $p7 -BaseUrl $PartServerUrl -Progress $cb
    Check 'the fetch completed' ($ok -eq $true)
    $exe = Join-Path (Join-Path $p7 'qemu') 'qemu-system-x86_64.exe'
    Check 'the emulator is where the app looks for it' (Test-Path -LiteralPath $exe)
    $files = @(Get-ChildItem -LiteralPath (Join-Path $p7 'qemu') -Recurse -File)
    Check 'all 184 files arrived' ($files.Count -ge 184) ('got: ' + $files.Count)
    Check 'progress was reported with percentages' ((($msgs -join ' ') -match '\d+%'))
    Check 'the engine reads as ready' ((Get-EngineState -Root $p7) -eq 'ready')
    Check 'the version was written down' (Test-Path -LiteralPath (Join-Path (Join-Path $p7 'qemu') '.installed'))

    $p8 = New-FakeProduct -Dir (Join-Path $tmp 'fetch-404')
    $err = ''
    try { [void](Install-Engine -Root $p8 -BaseUrl ($PartServerUrl.TrimEnd('/') + '/not-there')) } catch { $err = $_.Exception.Message }
    Check 'a missing file says so in plain words' ($err -like '*no longer has the file*') ('got: ' + $err)
} else {
    Write-Host '  (skipped: no -PartServerUrl given)'
}

if ($BadPartServerUrl -ne '') {
    Write-Host 'a damaged download'
    $p9 = New-FakeProduct -Dir (Join-Path $tmp 'fetch-bad')
    $err = ''
    try { [void](Install-Engine -Root $p9 -BaseUrl $BadPartServerUrl) } catch { $err = $_.Exception.Message }
    Check 'a part that fails its checksum is refused' ($err -like '*damaged*') ('got: ' + $err)
    Check 'nothing was unpacked from it' (-not (Test-Path -LiteralPath (Join-Path $p9 'qemu')))
}

Write-Host 'the parts beside the app'
if ($PartsDir -ne '') {
    $names = @((Get-EngineSource -Root $ProductRoot).parts | ForEach-Object { $_.name })

    $pA = New-FakeProduct -Dir (Join-Path $tmp 'local-ok')
    New-Item -ItemType Directory -Path (Join-Path $pA 'engine-parts') -Force | Out-Null
    foreach ($n in $names) { Copy-Item -LiteralPath (Join-Path $PartsDir $n) -Destination (Join-Path (Join-Path $pA 'engine-parts') $n) }
    $msgs = New-Object System.Collections.ArrayList
    $ok = Install-Engine -Root $pA -Progress { param($m) [void]$msgs.Add([string]$m) }
    Check 'the parts beside the app are used without a download' ($ok -eq $true)
    Check 'no download happened' (-not (($msgs -join ' ') -match 'Downloading'))
    Check 'all 184 files came out of the local parts' (@(Get-ChildItem -LiteralPath (Join-Path $pA 'qemu') -Recurse -File).Count -ge 184)
    Check 'the engine reads as ready afterwards' ((Get-EngineState -Root $pA) -eq 'ready')

    $pB = New-FakeProduct -Dir (Join-Path $tmp 'local-missing')
    New-Item -ItemType Directory -Path (Join-Path $pB 'engine-parts') -Force | Out-Null
    foreach ($n in $names) { if ($n -ne $names[1]) { Copy-Item -LiteralPath (Join-Path $PartsDir $n) -Destination (Join-Path (Join-Path $pB 'engine-parts') $n) } }
    $err = ''
    if ($PartServerUrl -ne '') {
        try { [void](Install-Engine -Root $pB -BaseUrl ($PartServerUrl.TrimEnd('/') + '/gone')) } catch { $err = $_.Exception.Message }
        Check 'a missing part falls through to the download and says so' ($err -like '*no longer has the file*') ('got: ' + $err)
    } else {
        Write-Host '  (missing-part download fallback skipped: no -PartServerUrl)'
    }
    Check 'nothing was unpacked when a part was missing' (-not (Test-Path -LiteralPath (Join-Path $pB 'qemu')))

    $pC = New-FakeProduct -Dir (Join-Path $tmp 'local-corrupt')
    New-Item -ItemType Directory -Path (Join-Path $pC 'engine-parts') -Force | Out-Null
    foreach ($n in $names) { Copy-Item -LiteralPath (Join-Path $PartsDir $n) -Destination (Join-Path (Join-Path $pC 'engine-parts') $n) }
    $target = Join-Path (Join-Path $pC 'engine-parts') $names[1]
    $bytes = [System.IO.File]::ReadAllBytes($target)
    $bytes[[int]($bytes.Length / 2)] = $bytes[[int]($bytes.Length / 2)] -bxor 0xFF
    [System.IO.File]::WriteAllBytes($target, $bytes)
    $err = ''
    try { [void](Install-Engine -Root $pC) } catch { $err = $_.Exception.Message }
    Check 'a corrupt part beside the app is refused' ($err -like '*damaged*') ('got: ' + $err)
    Check 'nothing was unpacked from a corrupt part' (-not (Test-Path -LiteralPath (Join-Path $pC 'qemu')))
} else {
    Write-Host '  (skipped: no -PartsDir given)'
}

Write-Host 'Windows PowerShell 5.1 compatibility (heuristic)'
$bad = @()
foreach ($f in @(Get-ChildItem -LiteralPath (Join-Path $ProductRoot 'app') -Filter *.ps1 -File) +
                @(Get-ChildItem -LiteralPath (Join-Path $ProductRoot 'engine') -Filter *.ps1 -File) +
                @(Get-Item -LiteralPath (Join-Path $ProductRoot 'branding.ps1'))) {
    $text = Get-Content -LiteralPath $f.FullName -Raw
    foreach ($pattern in @('\?\?', '\?\.[A-Za-z]', '-AsHashtable', '-Parallel', 'ConvertFrom-Json\s+-Depth', '\$using:')) {
        if ($text -match $pattern) { $bad += ($f.Name + ' uses ' + $pattern) }
    }
}
Check 'no PowerShell 7 only syntax found' ($bad.Count -eq 0) ($bad -join '; ')

Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue

Write-Host ''
Write-Host ("passed: $script:Pass   failed: $script:Fail")
if ($script:Fail -gt 0) { exit 1 }
exit 0
