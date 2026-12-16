# DroidDock logic, second implementation.
#
# Written from documentation only: the published Android binary XML layout, the zip and
# PE formats, the .NET Framework and PowerShell 5.1 reference, and QEMU's own manual.
# No window code lives here, so every function can be tested without a display.
#
# The public names below are the contract the tests use. Everything inside them is new.

# ---------------------------------------------------------------- identity ---
function Get-Branding {
    param([string]$Root)

    $file = Join-Path $Root 'branding.ps1'
    $fallback = @{ Name = 'DroidDock'; Tagline = ''; Version = '0.0.0' }
    if (-not (Test-Path -LiteralPath $file)) { return $fallback }

    $loaded = & $file
    if ($loaded -isnot [hashtable]) { return $fallback }
    if (-not $loaded['Name']) { return $fallback }
    return $loaded
}

# ------------------------------------------------------------------ engine ---
function Get-EngineScript {
    param([string]$Root)
    Join-Path (Join-Path $Root 'engine') 'start-guest.ps1'
}

function Get-HostExe {
    # Windows PowerShell 5.1 is what ships with Windows. The tests run on pwsh, so the
    # host can be pointed elsewhere without touching the code.
    if ($env:DROIDDOCK_POWERSHELL) { return $env:DROIDDOCK_POWERSHELL }
    'powershell.exe'
}

function Invoke-Engine {
    # Runs the engine with -Json and reads its answer. Returns a hashtable with
    # Ok, Data, Error, ExitCode and Raw. Never throws: the window has to survive.
    param(
        [string]$Root,
        [string[]]$Arguments = @(),
        [int]$TimeoutSec = 300
    )
    $answer = @{ Ok = $false; Data = $null; Error = ''; ExitCode = -1; Raw = '' }
    $script = Get-EngineScript -Root $Root

    if (-not (Test-Path -LiteralPath $script)) {
        $answer.Error = "The engine file is missing: $script"
        return $answer
    }

    $start = New-Object System.Diagnostics.ProcessStartInfo
    $start.FileName = (Get-HostExe)
    $start.Arguments = '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' + $script + '" ' +
                       ($Arguments -join ' ') + ' -Json'
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.WorkingDirectory = $Root

    $proc = New-Object System.Diagnostics.Process
    $proc.StartInfo = $start
    try {
        [void]$proc.Start()
    } catch {
        $answer.Error = 'Windows would not start PowerShell: ' + $_.Exception.Message
        return $answer
    }

    $out = $proc.StandardOutput.ReadToEndAsync()
    $err = $proc.StandardError.ReadToEndAsync()
    if (-not $proc.WaitForExit($TimeoutSec * 1000)) {
        try { $proc.Kill() } catch { }
        $answer.Error = "The engine did not answer within $TimeoutSec seconds."
        return $answer
    }

    $answer.ExitCode = $proc.ExitCode
    $answer.Raw = (($out.Result) + ($err.Result)).Trim()

    $json = $null
    foreach ($line in ($out.Result -split "`r?`n")) {
        $trimmed = $line.Trim()
        if (-not $trimmed.StartsWith('{')) { continue }
        try { $json = $trimmed | ConvertFrom-Json } catch { $json = $null }
        if ($json) { break }
    }

    if ($null -eq $json) {
        if ($answer.Raw -ne '') {
            $answer.Error = 'The engine gave an answer I could not read: ' + $answer.Raw
        } else {
            $answer.Error = "The engine stopped without saying anything (exit code $($proc.ExitCode))."
        }
        return $answer
    }

    $answer.Data = $json
    $flagged = $json.PSObject.Properties['ok']
    if ($flagged -and $json.ok) {
        $answer.Ok = $true
        return $answer
    }
    $told = $json.PSObject.Properties['error']
    if ($told -and $json.error) {
        $answer.Error = [string]$json.error
    } else {
        $answer.Error = 'The engine reported a problem without saying what it was.'
    }
    return $answer
}

# --------------------------------------------------------------- preflight ---
function Get-Preflight {
    param([string]$Root)

    $check = Invoke-Engine -Root $Root -Arguments @('-Check') -TimeoutSec 60
    $carried = $false
    if ($check.Data) { $carried = [bool]$check.Data.PSObject.Properties['items'] }
    if ($carried) { return @($check.Data.items) }

    $why = $check.Error
    if ($why -eq '') { $why = 'The check did not answer.' }
    return @([pscustomobject]@{
        id = 'engine'; label = 'The engine check'; state = 'missing'; detail = $why
        fix = 'The engine file is engine\start-guest.ps1. If it is not there, the app folder was not copied whole.'
    })
}

function Test-ReadyToBoot {
    param([object[]]$Items)

    foreach ($item in $Items) {
        $blocks = @('qemu', 'qemushare', 'iso')
        if ($blocks -notcontains $item.id) { continue }
        if ($item.state -ne 'ok') { return $false }
    }
    $true
}

function Get-ProblemLines {
    param([object[]]$Items)

    $priority = @('qemu', 'qemushare', 'iso', 'port', 'helper', 'adb', 'apks', 'engine')
    $lines = New-Object System.Collections.Generic.List[string]

    foreach ($wanted in $priority) {
        foreach ($item in $Items) {
            if ($item.id -ne $wanted) { continue }
            if ($item.state -eq 'ok') { continue }
            $lines.Add(('{0}: {1}' -f $item.label, $item.detail))
            $hasFix = [bool]$item.PSObject.Properties['fix']
            if ($hasFix -and $item.fix) { $lines.Add('   ' + $item.fix) }
        }
    }
    foreach ($item in $Items) {
        if ($priority -contains $item.id) { continue }
        if ($item.state -eq 'ok') { continue }
        $lines.Add(('{0}: {1}' -f $item.label, $item.detail))
        $hasFix = [bool]$item.PSObject.Properties['fix']
        if ($hasFix -and $item.fix) { $lines.Add('   ' + $item.fix) }
    }
    $lines.ToArray()
}

function Get-StatusLine {
    param([object[]]$Items, [int]$AppCount)

    $wrong = 0
    foreach ($item in $Items) { if ($item.state -ne 'ok') { $wrong++ } }
    if ($wrong -eq 0) {
        return ("Ready. {0} app(s) in the folder, nothing missing." -f $AppCount)
    }
    return ("{0} thing(s) to sort out before Android can start. {1} app(s) in the folder." -f $wrong, $AppCount)
}

function Format-Size {
    param([double]$Mb)

    if ($Mb -ge 1024) { return ('{0:N1} GB' -f ($Mb / 1024)) }
    return ('{0:N0} MB' -f $Mb)
}

# ------------------------------------------------------------- apk reading ---
function Get-Int16 {
    param([byte[]]$Data, [int]$At)
    [int]$Data[$At] -bor ([int]$Data[$At + 1] -shl 8)
}

function Get-Int32 {
    param([byte[]]$Data, [int]$At)
    ([uint32]$Data[$At]) -bor ([uint32]$Data[$At + 1] -shl 8) -bor
        ([uint32]$Data[$At + 2] -shl 16) -bor ([uint32]$Data[$At + 3] -shl 24)
}

function Get-PoolEntry {
    # One string out of a binary XML string pool, either encoding.
    param([byte[]]$Data, [int]$At, [bool]$Utf8)

    if ($Utf8) {
        $first = [int]$Data[$At]
        if ($first -band 0x80) { $At += 2 } else { $At += 1 }
        $second = [int]$Data[$At]
        if ($second -band 0x80) {
            $chars = (($second -band 0x7F) -shl 8) -bor [int]$Data[$At + 1]
            $At += 2
        } else {
            $chars = $second
            $At += 1
        }
        if ($chars -lt 0 -or ($At + $chars) -gt $Data.Length) { return '' }
        return [System.Text.Encoding]::UTF8.GetString($Data, $At, $chars)
    }

    $word = (Get-Int16 $Data $At)
    if ($word -band 0x8000) {
        $chars = (($word -band 0x7FFF) -shl 16) -bor (Get-Int16 $Data ($At + 2))
        $At += 4
    } else {
        $chars = $word
        $At += 2
    }
    if ($chars -lt 0 -or ($At + ($chars * 2)) -gt $Data.Length) { return '' }
    return [System.Text.Encoding]::Unicode.GetString($Data, $At, $chars * 2)
}

function Read-ApkManifestBytes {
    # The manifest out of the APK, or $null when the file is not a readable APK.
    param([string]$Path)

    try {
        Add-Type -AssemblyName System.IO.Compression.FileSystem -ErrorAction Stop
        $zip = [System.IO.Compression.ZipFile]::OpenRead($Path)
        try {
            $entry = $zip.Entries | Where-Object { $_.FullName -eq 'AndroidManifest.xml' } | Select-Object -First 1
            if (-not $entry) { return $null }
            $buffer = New-Object System.IO.MemoryStream
            $stream = $entry.Open()
            try { $stream.CopyTo($buffer) } finally { $stream.Dispose() }
            return $buffer.ToArray()
        } finally {
            $zip.Dispose()
        }
    } catch {
        return $null
    }
}

function Get-ApkManifest {
    # Package, versions, SDK levels and the launcher screen, read straight out of the file.
    param([string]$Path)

    $bytes = Read-ApkManifestBytes -Path $Path
    if ($null -eq $bytes) { return $null }
    if ($bytes.Length -lt 8) { return $null }
    if ((Get-Int16 $bytes 0) -ne 0x0003) { return $null }

    $found = [ordered]@{
        Package = ''; VersionName = ''; VersionCode = 0
        MinSdk = 0; TargetSdk = 0; LaunchActivity = ''; Label = ''
    }
    $pool = @()
    $cursor = (Get-Int16 $bytes 2)
    $open = New-Object System.Collections.Generic.List[string]
    $candidate = ''
    $hasMain = $false
    $hasLauncher = $false

    while (($cursor + 8) -le $bytes.Length) {
        $kind = Get-Int16 $bytes $cursor
        $length = Get-Int32 $bytes ($cursor + 4)
        if ($length -le 0) { break }
        if (($cursor + $length) -gt $bytes.Length) { break }

        if ($kind -eq 0x0001) {
            $count = Get-Int32 $bytes ($cursor + 8)
            $flags = Get-Int32 $bytes ($cursor + 16)
            $base = $cursor + (Get-Int32 $bytes ($cursor + 20))
            $utf8 = [bool]($flags -band 0x100)
            $pool = New-Object System.Collections.Generic.List[string]
            for ($i = 0; $i -lt $count; $i++) {
                $offset = Get-Int32 $bytes ($cursor + 28 + ($i * 4))
                $pool.Add((Get-PoolEntry -Data $bytes -At ($base + $offset) -Utf8 $utf8))
            }
        } elseif ($kind -eq 0x0102) {
            $nameIndex = Get-Int32 $bytes ($cursor + 20)
            $attributesAt = Get-Int16 $bytes ($cursor + 24)
            $attributeSize = Get-Int16 $bytes ($cursor + 26)
            $attributeCount = Get-Int16 $bytes ($cursor + 28)

            $element = ''
            if ($nameIndex -lt $pool.Count) { $element = $pool[$nameIndex] }

            $values = @{}
            for ($a = 0; $a -lt $attributeCount; $a++) {
                $at = $cursor + 16 + $attributesAt + ($a * $attributeSize)
                if (($at + 20) -gt $bytes.Length) { break }
                $attributeName = Get-Int32 $bytes ($at + 4)
                if ($attributeName -ge $pool.Count) { continue }
                $type = [int]$bytes[$at + 15]
                $value = Get-Int32 $bytes ($at + 16)
                if ($type -eq 0x03 -and $value -lt $pool.Count) {
                    $values[$pool[$attributeName]] = $pool[$value]
                } else {
                    $values[$pool[$attributeName]] = [string]$value
                }
            }

            switch ($element) {
                'manifest' {
                    if ($values.ContainsKey('package')) { $found.Package = $values['package'] }
                    if ($values.ContainsKey('versionName')) { $found.VersionName = $values['versionName'] }
                    if ($values.ContainsKey('versionCode')) {
                        $number = 0
                        if ([int]::TryParse($values['versionCode'], [ref]$number)) { $found.VersionCode = $number }
                    }
                }
                'uses-sdk' {
                    if ($values.ContainsKey('minSdkVersion')) {
                        $number = 0
                        if ([int]::TryParse($values['minSdkVersion'], [ref]$number)) { $found.MinSdk = $number }
                    }
                    if ($values.ContainsKey('targetSdkVersion')) {
                        $number = 0
                        if ([int]::TryParse($values['targetSdkVersion'], [ref]$number)) { $found.TargetSdk = $number }
                    }
                }
                'application' {
                    if ($values.ContainsKey('label')) { $found.Label = $values['label'] }
                }
                'activity' {
                    $candidate = ''
                    if ($values.ContainsKey('name')) { $candidate = $values['name'] }
                    $hasMain = $false
                    $hasLauncher = $false
                }
                'activity-alias' {
                    $candidate = ''
                    if ($values.ContainsKey('name')) { $candidate = $values['name'] }
                    $hasMain = $false
                    $hasLauncher = $false
                }
                'action' {
                    if ($values.ContainsKey('name') -and $values['name'] -eq 'android.intent.action.MAIN') {
                        $hasMain = $true
                    }
                }
                'category' {
                    if ($values.ContainsKey('name') -and $values['name'] -eq 'android.intent.category.LAUNCHER') {
                        $hasLauncher = $true
                    }
                }
            }
            $open.Add($element)
        } elseif ($kind -eq 0x0103) {
            if ($open.Count -gt 0) {
                $closed = $open[$open.Count - 1]
                $open.RemoveAt($open.Count - 1)
                $wasActivity = ($closed -eq 'activity' -or $closed -eq 'activity-alias')
                if ($wasActivity -and $hasMain -and $hasLauncher -and $found.LaunchActivity -eq '') {
                    if ($candidate -ne '') { $found.LaunchActivity = $candidate }
                }
            }
        }
        $cursor += $length
    }

    if ($found.LaunchActivity.StartsWith('.')) {
        $found.LaunchActivity = $found.Package + $found.LaunchActivity
    }
    if ($found.Package -eq '' -and $found.LaunchActivity -eq '') { return $null }

    [pscustomobject]$found
}

function Get-AppList {
    # Every .apk in apks\, with what the file itself says about it.
    param([string]$Root)

    $folder = Join-Path $Root 'apks'
    $apps = New-Object System.Collections.Generic.List[object]
    if (-not (Test-Path -LiteralPath $folder)) { return @() }

    $files = @(Get-ChildItem -LiteralPath $folder -Filter *.apk -File -ErrorAction SilentlyContinue | Sort-Object Name)
    foreach ($file in $files) {
        $manifest = Get-ApkManifest -Path $file.FullName
        $entry = [pscustomobject]@{
            Label = [System.IO.Path]::GetFileNameWithoutExtension($file.Name)
            Package = ''
            Activity = ''
            MinSdk = 0
            File = $file.FullName
            FileName = $file.Name
            SizeMb = [math]::Round($file.Length / 1MB, 1)
            Note = ''
            CanOpen = $false
        }
        if ($manifest) {
            $entry.Package = $manifest.Package
            $entry.Activity = $manifest.LaunchActivity
            $entry.MinSdk = $manifest.MinSdk
            if ($manifest.Label -ne '' -and $manifest.Label -notmatch '^@') { $entry.Label = $manifest.Label }
            if ($manifest.LaunchActivity -eq '') {
                $entry.Note = 'This file has no launcher screen, so Android cannot open it on its own.'
            }
            $entry.CanOpen = ($manifest.Package -ne '' -and $manifest.LaunchActivity -ne '')
        } else {
            $entry.Note = 'I could not read this file as an Android app.'
        }
        $apps.Add($entry)
    }
    $apps.ToArray()
}

# -------------------------------------------------------------------- store ---
function Get-StoreFolder {
    param([string]$Root)
    $folder = Join-Path $Root 'store'
    if (-not (Test-Path -LiteralPath $folder)) { New-Item -ItemType Directory -Path $folder -Force | Out-Null }
    $folder
}

function ConvertFrom-StoreIndex {
    # Turns the F-Droid index into the compact catalogue the store searches.
    # One entry per package, newest version first. An app with no APK in the index becomes a
    # link-only entry: the store offers its own page instead of a download.
    param([string]$IndexPath, [string]$CataloguePath)

    $index = Get-Content -LiteralPath $IndexPath -Raw | ConvertFrom-Json
    $apps = @()
    if ($index.PSObject.Properties['apps']) { $apps = @($index.apps) }
    if ($apps.Count -eq 0) { throw 'That file is not an F-Droid index: it has no apps list.' }

    $byPackage = @{}
    if ($index.PSObject.Properties['packages']) {
        foreach ($property in $index.packages.PSObject.Properties) { $byPackage[$property.Name] = @($property.Value) }
    }

    $catalogue = New-Object System.Collections.Generic.List[object]
    foreach ($app in $apps) {
        $package = [string]$app.package
        if ($package -eq '') { continue }
        $entry = [ordered]@{
            package = $package
            name = [string]$app.name
            summary = [string]$app.summary
            license = [string]$app.license
            versionName = ''
            versionCode = 0
            size = 0
            hash = ''
            apkName = ''
            minSdk = 0
        }
        if ($byPackage.ContainsKey($package)) {
            $versions = $byPackage[$package]
            $best = $null
            foreach ($candidate in $versions) {
                if ($null -eq $best) { $best = $candidate; continue }
                if ([int]$candidate.versionCode -gt [int]$best.versionCode) { $best = $candidate }
            }
            if ($null -ne $best) {
                $entry.versionName = [string]$best.versionName
                $entry.versionCode = [int]$best.versionCode
                $entry.size = [int64]$best.size
                $entry.hash = [string]$best.hash
                $entry.apkName = [string]$best.apkName
                $entry.minSdk = [int]$best.minSdkVersion
            }
        }
        $catalogue.Add([pscustomobject]$entry)
    }

    $packed = $catalogue.ToArray() | ConvertTo-Json -Depth 4 -Compress
    Set-Content -LiteralPath $CataloguePath -Value $packed -Encoding UTF8
    $catalogue.Count
}

function Get-StoreCatalogue {
    # The cached catalogue, or an empty list when nothing has been imported yet.
    param([string]$Root)

    $file = Join-Path (Get-StoreFolder -Root $Root) 'catalogue.json'
    if (-not (Test-Path -LiteralPath $file)) { return @() }
    try {
        $loaded = Get-Content -LiteralPath $file -Raw | ConvertFrom-Json
    } catch {
        return @()
    }
    if ($null -eq $loaded) { return @() }
    @($loaded)
}

function Find-StoreApp {
    # Name first, package second, summary last. Starts-with beats contains.
    param([object[]]$Catalogue, [string]$Query, [int]$Limit = 40)

    $wanted = $Query.Trim().ToLower()
    if ($wanted -eq '') { return @() }

    $scored = New-Object System.Collections.Generic.List[object]
    foreach ($entry in $Catalogue) {
        $name = ([string]$entry.name).ToLower()
        $package = ([string]$entry.package).ToLower()
        $summary = ([string]$entry.summary).ToLower()

        $score = 0
        if ($name -eq $wanted) { $score = 100 }
        elseif ($name.StartsWith($wanted)) { $score = 80 }
        elseif ($name.Contains($wanted)) { $score = 60 }
        elseif ($package.Contains($wanted)) { $score = 40 }
        elseif ($summary.Contains($wanted)) { $score = 20 }
        if ($score -eq 0) { continue }
        $scored.Add([pscustomobject]@{ score = $score; entry = $entry })
    }
    $ordered = $scored | Sort-Object -Property @{ Expression = 'score'; Descending = $true },
                                              @{ Expression = { $_.entry.name } }
    @($ordered | Select-Object -First $Limit | ForEach-Object { $_.entry })
}

function Get-StoreEntry {
    param([object[]]$Catalogue, [string]$Package)

    foreach ($entry in $Catalogue) {
        if ($entry.package -eq $Package) { return $entry }
    }
    $null
}

function Get-StoreEntryState {
    # What can be done with one catalogue entry, in words the window can show.
    param([object]$Entry)

    if ($null -eq $Entry) { return 'nothing selected' }
    if ([string]$Entry.apkName -eq '') { return 'opens the vendor page' }
    if ([int64]$Entry.size -le 0) { return 'no download size published' }
    ('download ' + (Format-Size -Mb ([math]::Round($Entry.size / 1MB, 1))) + ', then install')
}

function Install-StoreApp {
    # Downloads one APK from the index, checks its SHA-256, then hands it to the engine to
    # install in the guest. Nothing is installed from a file whose hash does not match.
    param(
        [string]$Root,
        [object]$Entry,
        [string]$BaseAddress = 'https://f-droid.org/repo',
        [scriptblock]$Progress
    )

    if ($null -eq $Entry) { throw 'No app was chosen.' }
    if ([string]$Entry.apkName -eq '') {
        throw ('There is no download for ' + $Entry.package + ' in the index. Its own page is the way to get it.')
    }

    $cache = Join-Path (Get-StoreFolder -Root $Root) 'cache'
    if (-not (Test-Path -LiteralPath $cache)) { New-Item -ItemType Directory -Path $cache -Force | Out-Null }
    $target = Join-Path $cache ([string]$Entry.apkName)

    if (Test-Path -LiteralPath $target) {
        $have = (Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash.ToLower()
        if ($have -eq ([string]$Entry.hash).ToLower()) {
            if ($Progress) { & $Progress ('Already downloaded: ' + $Entry.apkName) }
        } else {
            Remove-Item -LiteralPath $target -Force -ErrorAction SilentlyContinue
        }
    }

    if (-not (Test-Path -LiteralPath $target)) {
        $url = $BaseAddress.TrimEnd('/') + '/' + [string]$Entry.apkName
        if ($Progress) { & $Progress ('Downloading ' + $Entry.apkName) }
        [void](Save-RemoteFile -Url $url -To $target -Progress $Progress -Label ('Downloading ' + $Entry.apkName) -Whole ([int64]$Entry.size))
    }

    if ($Progress) { & $Progress ('Checking ' + $Entry.apkName) }
    $actual = (Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash.ToLower()
    if ($actual -ne ([string]$Entry.hash).ToLower()) {
        Remove-Item -LiteralPath $target -Force -ErrorAction SilentlyContinue
        throw ('The download arrived damaged: ' + $Entry.apkName + ' does not match the hash in the index, so nothing was installed.')
    }

    $answer = Invoke-Engine -Root $Root -Arguments @('-Install', ('"' + $target + '"')) -TimeoutSec 300
    if (-not $answer.Ok) { throw $answer.Error }
    $answer.Data.message
}

function Update-StoreCatalogue {
    # Fetches F-Droid's index and turns it into the cached catalogue.
    # The index comes as a jar: a zip holding index-v1.json. It is 18 MB on the wire and the
    # JSON inside is about 77 MB, so this is a one-off that takes a while, not a search step.
    param([string]$Root, [string]$IndexUrl = 'https://f-droid.org/repo/index-v1.jar', [string]$IndexFile = '', [scriptblock]$Progress)

    $folder = Get-StoreFolder -Root $Root
    $jar = Join-Path $folder 'index-v1.jar'
    $json = Join-Path $folder 'index-v1.json'

    try {
        $now = [System.Net.ServicePointManager]::SecurityProtocol
        [System.Net.ServicePointManager]::SecurityProtocol = $now -bor [System.Net.SecurityProtocolType]::Tls12
    } catch { }

    if ($IndexFile -ne '') {
        # Used by the tests: read a jar that is already on disk, no network involved.
        Copy-Item -LiteralPath $IndexFile -Destination $jar -Force
    } else {
        if ($Progress) { & $Progress 'Downloading the F-Droid index (about 18 MB, once)' }
        [void](Save-RemoteFile -Url $IndexUrl -To $jar -Progress $Progress -Label 'Downloading the index')
    }

    if ($Progress) { & $Progress 'Unpacking the index' }
    Add-Type -AssemblyName System.IO.Compression.FileSystem -ErrorAction Stop
    $zip = [System.IO.Compression.ZipFile]::OpenRead($jar)
    try {
        $entry = $zip.Entries | Where-Object { $_.FullName -eq 'index-v1.json' } | Select-Object -First 1
        if (-not $entry) { throw 'That index archive does not contain index-v1.json.' }
        if (Test-Path -LiteralPath $json) { Remove-Item -LiteralPath $json -Force }
        [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $json, $true)
    } finally {
        $zip.Dispose()
    }

    if ($Progress) { & $Progress 'Reading the catalogue. This is the slow part.' }
    $count = ConvertFrom-StoreIndex -IndexPath $json -CataloguePath (Join-Path $folder 'catalogue.json')
    Remove-Item -LiteralPath $json -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $jar -Force -ErrorAction SilentlyContinue
    if ($Progress) { & $Progress ("Catalogue ready: $count apps.") }
    $count
}

# ----------------------------------------------------------------- settings ---
function Get-Settings {
    # The values the Settings view edits, read from engine\config.txt.
    param([string]$Root)

    $settings = @{ memory = '3072'; cores = '4'; port = '5555'; iso = ''; adb = '' }
    $file = Join-Path (Join-Path $Root 'engine') 'config.txt'
    if (-not (Test-Path -LiteralPath $file)) { return $settings }

    foreach ($line in Get-Content -LiteralPath $file) {
        $trimmed = $line.Trim()
        if ($trimmed -eq '' -or $trimmed.StartsWith('#')) { continue }
        $pair = $trimmed -split '=', 2
        if ($pair.Count -ne 2) { continue }
        $settings[$pair[0].Trim().ToLower()] = $pair[1].Trim()
    }
    $settings
}

function Save-Settings {
    # Writes memory, cores and port back into engine\config.txt, keeping the comments.
    param([string]$Root, [string]$Memory, [string]$Cores, [string]$Port)

    $memoryNumber = 0
    $coresNumber = 0
    $portNumber = 0
    if (-not [int]::TryParse($Memory, [ref]$memoryNumber) -or $memoryNumber -lt 512 -or $memoryNumber -gt 16384) {
        throw 'Memory has to be a number of megabytes between 512 and 16384.'
    }
    if (-not [int]::TryParse($Cores, [ref]$coresNumber) -or $coresNumber -lt 1 -or $coresNumber -gt 16) {
        throw 'Cores has to be a number between 1 and 16.'
    }
    if (-not [int]::TryParse($Port, [ref]$portNumber) -or $portNumber -lt 1024 -or $portNumber -gt 65535) {
        throw 'The port has to be a number between 1024 and 65535.'
    }

    $file = Join-Path (Join-Path $Root 'engine') 'config.txt'
    $wanted = @{ memory = [string]$memoryNumber; cores = [string]$coresNumber; port = [string]$portNumber }
    $written = New-Object System.Collections.Generic.List[string]
    $seen = @{}

    if (Test-Path -LiteralPath $file) {
        foreach ($line in Get-Content -LiteralPath $file) {
            $trimmed = $line.Trim()
            $pair = $trimmed -split '=', 2
            $key = ''
            if ($trimmed -ne '' -and -not $trimmed.StartsWith('#') -and $pair.Count -eq 2) { $key = $pair[0].Trim().ToLower() }
            if ($key -ne '' -and $wanted.ContainsKey($key)) {
                $written.Add($key + '=' + $wanted[$key])
                $seen[$key] = $true
            } else {
                $written.Add($line)
            }
        }
    }
    foreach ($key in @('memory', 'cores', 'port')) {
        if (-not $seen.ContainsKey($key)) { $written.Add($key + '=' + $wanted[$key]) }
    }
    Set-Content -LiteralPath $file -Value $written -Encoding ASCII
    $true
}

function Get-InstalledEngineVersion {
    # What the last unpack actually was, as recorded in qemu\.installed.
    param([string]$Root)

    $marker = Join-Path (Join-Path $Root 'qemu') '.installed'
    if (-not (Test-Path -LiteralPath $marker)) { return '' }
    (Get-Content -LiteralPath $marker -TotalCount 1)
}

# ---------------------------------------------------------- engine payload ---
function Get-EngineSource {
    # engine\source.json: which archives, where from, what they must weigh.
    param([string]$Root)

    $nothing = [pscustomobject]@{ version = ''; source_url = ''; source_offer = ''; parts = @() }
    $file = Join-Path (Join-Path $Root 'engine') 'source.json'
    if (-not (Test-Path -LiteralPath $file)) { return $nothing }

    $read = $null
    try { $read = Get-Content -LiteralPath $file -Raw | ConvertFrom-Json } catch { return $nothing }
    if (-not $read.PSObject.Properties['parts']) { return $nothing }
    $read
}

function Get-EngineState {
    param([string]$Root)

    $exe = Join-Path (Join-Path $Root 'qemu') 'qemu-system-x86_64.exe'
    if (Test-Path -LiteralPath $exe) { return 'ready' }
    if (Test-Path -LiteralPath (Join-Path $Root 'qemu')) { return 'partial' }
    'missing'
}

function Get-NetworkAdvice {
    # A network failure turned into a sentence with the next step in it.
    param($Failure)

    $code = ''
    try { if ($Failure.Response) { $code = [int]$Failure.Response.StatusCode } } catch { }
    if ($code -eq 404) {
        return 'The download address no longer has the file (404). The release it points at may have been replaced.'
    }

    $state = ''
    try { $state = [string]$Failure.Status } catch { }
    if ($state -match 'NameResolution') {
        return 'This PC could not look up the download address. A company network or a firewall is the usual cause. Ask for the three engine-parts files instead and put them in the engine-parts folder.'
    }
    if ($state -match 'ConnectFailure|Proxy|Timeout|Trust|SecureChannel') {
        return 'This PC could not open a connection to the download address. A company network, a proxy or a firewall is the usual cause. Ask for the three engine-parts files instead and put them in the engine-parts folder.'
    }
    'The download failed: ' + $Failure.Message
}

function Save-RemoteFile {
    # Streams one URL to disk, reporting progress against the whole download.
    param(
        [string]$Url,
        [string]$To,
        [scriptblock]$Progress,
        [string]$Label = 'Downloading',
        [int64]$SoFar = 0,
        [int64]$Whole = 0
    )

    $request = $null
    try { $request = [System.Net.HttpWebRequest]::Create($Url) } catch { throw ('That download address is not usable: ' + $Url) }
    $request.UserAgent = 'DroidDock/1.0'
    $request.Timeout = 30000
    $request.ReadWriteTimeout = 60000

    try {
        $response = $request.GetResponse()
    } catch [System.Net.WebException] {
        throw (Get-NetworkAdvice -Failure $_.Exception)
    }

    $written = 0
    try {
        $source = $response.GetResponseStream()
        $target = [System.IO.File]::Create($To)
        $block = New-Object byte[] 131072
        try {
            while ($true) {
                $read = $source.Read($block, 0, $block.Length)
                if ($read -le 0) { break }
                $target.Write($block, 0, $read)
                $written += $read
                if ($Progress -and $Whole -gt 0) {
                    & $Progress ($Label + ' ' + [int](100.0 * ($SoFar + $written) / [double]$Whole) + '%')
                }
            }
        } finally {
            $target.Close()
            $source.Close()
            $response.Close()
        }
    } catch {
        throw ('The download stopped part way: ' + $_.Exception.Message)
    }
    $written
}

function Install-Engine {
    # Uses the archives beside the app when they are there, otherwise fetches them.
    # Every archive is checked against its recorded SHA-256 before any of them is unpacked,
    # so a bad download or a bad copy leaves the folder exactly as it was.
    param(
        [string]$Root,
        [string]$BaseUrl = '',
        [scriptblock]$Progress
    )

    $source = Get-EngineSource -Root $Root
    $parts = @($source.parts)
    if ($parts.Count -eq 0) { throw 'engine\source.json has no download addresses in it.' }

    try {
        $now = [System.Net.ServicePointManager]::SecurityProtocol
        [System.Net.ServicePointManager]::SecurityProtocol = $now -bor [System.Net.SecurityProtocolType]::Tls12
    } catch { }

    $whole = [int64]0
    foreach ($part in $parts) { $whole += [int64]$part.bytes }

    $staging = Join-Path ([System.IO.Path]::GetTempPath()) ('droiddock-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Path $staging -Force | Out-Null
    $already = [int64]0
    $ready = New-Object System.Collections.ArrayList

    try {
        $beside = Join-Path $Root 'engine-parts'
        foreach ($part in $parts) {
            $name = [string]$part.name
            $copy = Join-Path $staging $name
            $local = Join-Path $beside $name

            if (Test-Path -LiteralPath $local) {
                if ($Progress) { & $Progress ('Using ' + $name + ' from the app folder') }
                Copy-Item -LiteralPath $local -Destination $copy -Force
            } else {
                $url = [string]$part.url
                if ($BaseUrl -ne '') { $url = $BaseUrl.TrimEnd('/') + '/' + $name }
                if ($Progress) { & $Progress ('Downloading ' + $name) }
                [void](Save-RemoteFile -Url $url -To $copy -Progress $Progress -Label ('Downloading ' + $name) -SoFar $already -Whole $whole)
            }

            if ($Progress) { & $Progress ('Checking ' + $name) }
            $actual = (Get-FileHash -LiteralPath $copy -Algorithm SHA256).Hash.ToLower()
            if ($actual -ne ([string]$part.sha256).ToLower()) {
                throw ('The download arrived damaged: ' + $name + ' does not match its checksum, so nothing was unpacked. Try again, or ask for the file itself.')
            }
            [void]$ready.Add(@{ Name = $name; Path = $copy })
            $already += [int64]$part.bytes
        }

        foreach ($item in $ready) {
            if ($Progress) { & $Progress ('Unpacking ' + $item.Name) }
            Expand-Archive -LiteralPath $item.Path -DestinationPath $Root -Force
            Remove-Item -LiteralPath $item.Path -Force -ErrorAction SilentlyContinue
        }
    } finally {
        Remove-Item -LiteralPath $staging -Recurse -Force -ErrorAction SilentlyContinue
    }

    if ((Get-EngineState -Root $Root) -ne 'ready') {
        throw 'The files unpacked but the emulator is not where it should be, so the archive contents are not what this version of the app expects.'
    }
    $marker = Join-Path (Join-Path $Root 'qemu') '.installed'
    Set-Content -LiteralPath $marker -Value ([string]$source.version) -Encoding ASCII
    if ($Progress) { & $Progress 'The engine is ready.' }
    $true
}
