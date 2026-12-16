# Main.ps1 - the window, built to the design in docs/apps-screen.png.
#
# Written from Microsoft's WPF, PowerShell and .NET Framework documentation: XamlReader for the
# layout, FindName to reach controls, tiles built in code, OpenFileDialog for Add APK, and a
# dispatcher pump so the window repaints while the engine downloads on the same thread.
#
# Every control on every view does something. Nothing here invents a state: a tile says
# "installed" unless Android is actually running and able to open it.

param([string]$Root = '')

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
if ($Root -eq '') { $Root = Split-Path -Parent $here }
$Root = (Resolve-Path -LiteralPath $Root).Path
$crashLog = Join-Path $Root 'droiddock-error.log'
$repoUrl = 'https://github.com/amdghedy/apk-on-pc'

$hide = @'
[DllImport("kernel32.dll")] public static extern IntPtr GetConsoleWindow();
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
'@
try {
    Add-Type -Namespace DroidDockNative -Name Console -MemberDefinition $hide -ErrorAction Stop
    $handle = [DroidDockNative.Console]::GetConsoleWindow()
    if ($handle -ne [IntPtr]::Zero) { [void][DroidDockNative.Console]::ShowWindow($handle, 0) }
} catch { }

function Write-Crash {
    param([string]$Text)
    try { Add-Content -LiteralPath $crashLog -Value ((Get-Date).ToString('s') + '  ' + $Text) } catch { }
    try { [System.Windows.MessageBox]::Show($Text, 'DroidDock', 'OK', 'Error') | Out-Null } catch { Write-Host $Text }
}

try {
    Add-Type -AssemblyName PresentationFramework -ErrorAction Stop
    Add-Type -AssemblyName PresentationCore -ErrorAction Stop
} catch {
    Write-Crash ('This PC cannot show the window because the .NET window components are missing. Details: ' + $_.Exception.Message)
    exit 1
}

. (Join-Path $here 'Core.ps1')

try {
    $brand = Get-Branding -Root $Root

    $markup = Get-Content -LiteralPath (Join-Path $here 'MainWindow.xaml') -Raw
    $markup = $markup.Replace('@@NAME@@', [string]$brand['Name'])
    $markup = $markup.Replace('@@TAGLINE@@', [string]$brand['Tagline'])
    $markup = $markup.Replace('@@VERSION@@', [string]$brand['Version'])
    $window = [System.Windows.Markup.XamlReader]::Parse($markup)

    $names = @('SideName', 'SideSubtitle', 'SideDot', 'SideEngineState',
               'NavApps', 'NavStore', 'NavSettings', 'NavUpdates', 'NavAbout',
               'ViewApps', 'ViewStore', 'ViewSettings', 'ViewUpdates', 'ViewAbout',
               'TxtStoreSearch', 'BtnStoreSearch', 'BtnStoreImport', 'StoreResults',
               'BtnStoreInstall', 'TxtStoreStatus',
               'TxtAppCount', 'TxtAppsNote', 'TilePanel', 'BtnAddApk',
               'TxtMemory', 'TxtCores', 'TxtPort', 'BtnSaveSettings', 'TxtSettingsStatus', 'TxtSettingsHint',
               'TxtInstalledVersion', 'TxtOfferedVersion', 'BtnCheckEngine', 'TxtUpdateStatus',
               'TxtAboutBody', 'BtnRepo',
               'TxtFooterEngine', 'TxtFooterImage', 'TxtFooterMode', 'TxtFooterGuest', 'BtnStartAndroid')
    $ui = @{}
    foreach ($name in $names) {
        $ui[$name] = $window.FindName($name)
        if ($null -eq $ui[$name]) { throw "The window is missing the control named $name." }
    }

    $state = @{ Apps = @(); Items = @(); GuestRunning = $false; GuestBooted = $false; Selected = $null; StoreRows = @() }

    $palette = @('#4C7DF0', '#2FA36B', '#E0574A', '#D08A2C', '#7C5CD6', '#2AA5B8', '#C7487E', '#5C7A99')
    $dim = '#8A93A3'
    $bright = '#FFFFFF'

    function Send-Repaint {
        [void][System.Windows.Threading.Dispatcher]::CurrentDispatcher.Invoke(
            [System.Windows.Threading.DispatcherPriority]::Background, [action]{})
    }

    function New-Brush {
        param([string]$Hex)
        $colour = [System.Windows.Media.ColorConverter]::ConvertFromString($Hex)
        New-Object System.Windows.Media.SolidColorBrush $colour
    }

    function Select-Nav {
        param([string]$Which)
        foreach ($pair in @(@('NavApps', 'ViewApps'), @('NavStore', 'ViewStore'),
                            @('NavSettings', 'ViewSettings'), @('NavUpdates', 'ViewUpdates'),
                            @('NavAbout', 'ViewAbout'))) {
            $isCurrent = ($pair[0] -eq $Which)
            if ($isCurrent) { $ui[$pair[0]].Background = (New-Brush '#232A37') } else { $ui[$pair[0]].Background = (New-Brush '#191D26') }
            if ($isCurrent) { $ui[$pair[0]].Foreground = (New-Brush $bright) } else { $ui[$pair[0]].Foreground = (New-Brush '#C8CFDB') }
            if ($isCurrent) { $ui[$pair[1]].Visibility = 'Visible' } else { $ui[$pair[1]].Visibility = 'Collapsed' }
        }
    }

    function Show-Tiles {
        $ui['TilePanel'].Children.Clear()
        $state.Apps = @(Get-AppList -Root $Root)
        $ui['TxtAppCount'].Text = "$($state.Apps.Count) installed"

        $index = 0
        foreach ($app in $state.Apps) {
            $initial = '?'
            if ($app.Label.Length -gt 0) { $initial = $app.Label.Substring(0, 1).ToUpper() }
            $colour = $palette[$index % $palette.Count]

            $tile = New-Object System.Windows.Controls.Border
            $tile.Width = 250
            $tile.Height = 108
            $tile.Margin = '0,0,14,14'
            $tile.CornerRadius = '8'
            $tile.Background = (New-Brush '#1C222D')
            $tile.BorderBrush = (New-Brush '#2A3140')
            $tile.BorderThickness = '1'
            $tile.Tag = $app
            $tile.Cursor = 'Hand'

            $stack = New-Object System.Windows.Controls.StackPanel
            $stack.Margin = '12,10,12,10'

            $badge = New-Object System.Windows.Controls.Border
            $badge.Width = 34
            $badge.Height = 34
            $badge.CornerRadius = '8'
            $badge.HorizontalAlignment = 'Left'
            $badge.Background = (New-Brush $colour)
            $letter = New-Object System.Windows.Controls.TextBlock
            $letter.Text = $initial
            $letter.Foreground = (New-Brush $bright)
            $letter.FontSize = 16
            $letter.FontWeight = 'SemiBold'
            $letter.HorizontalAlignment = 'Center'
            $letter.VerticalAlignment = 'Center'
            $badge.Child = $letter

            $title = New-Object System.Windows.Controls.TextBlock
            $title.Text = $app.Label
            $title.Foreground = (New-Brush $bright)
            $title.FontSize = 13
            $title.Margin = '0,10,0,0'
            $title.TextTrimming = 'CharacterEllipsis'

            $note = New-Object System.Windows.Controls.TextBlock
            if (-not $app.CanOpen) {
                if ($app.Package -eq '') { $note.Text = 'cannot be read' } else { $note.Text = 'no launcher screen' }
            } elseif ($state.GuestRunning) {
                $note.Text = 'ready to open'
            } else {
                $note.Text = 'installed'
            }
            $note.Foreground = (New-Brush $dim)
            $note.FontSize = 11
            $note.Margin = '0,4,0,0'

            [void]$stack.Children.Add($badge)
            [void]$stack.Children.Add($title)
            [void]$stack.Children.Add($note)
            $tile.Child = $stack

            $tile.Add_MouseLeftButtonDown({
                param($sender, $eventArgs)
                $state.Selected = $sender.Tag
                foreach ($child in $ui['TilePanel'].Children) {
                    $child.BorderBrush = (New-Brush '#2A3140')
                }
                $sender.BorderBrush = (New-Brush '#4C7DF0')
                if ($eventArgs.ClickCount -ge 2) { Open-Chosen }
            })
            $tile.Add_MouseEnter({ param($sender, $e) $sender.Background = (New-Brush '#222A38') })
            $tile.Add_MouseLeave({ param($sender, $e) $sender.Background = (New-Brush '#1C222D') })

            [void]$ui['TilePanel'].Children.Add($tile)
            $index++
        }
    }

    function Show-Settings {
        $settings = Get-Settings -Root $Root
        $ui['TxtMemory'].Text = [string]$settings['memory']
        $ui['TxtCores'].Text = [string]$settings['cores']
        $ui['TxtPort'].Text = [string]$settings['port']
        $ui['TxtSettingsHint'].Text = 'Software emulation: memory between 2048 and 4096 is the useful range, and 2 to 4 cores is faster than more. Changes take effect the next time Android starts.'
    }

    function Show-Updates {
        $installed = Get-InstalledEngineVersion -Root $Root
        if ($installed -eq '') { $ui['TxtInstalledVersion'].Text = 'Installed: nothing yet' }
        else { $ui['TxtInstalledVersion'].Text = 'Installed: ' + $installed }

        $offered = Get-EngineSource -Root $Root
        if ([string]$offered.version -eq '') { $ui['TxtOfferedVersion'].Text = 'Offered: engine\source.json is missing or unreadable' }
        else { $ui['TxtOfferedVersion'].Text = 'Offered by this copy of the app: ' + [string]$offered.version }

        $beside = @(Get-ChildItem -LiteralPath (Join-Path $Root 'engine-parts') -Filter *.zip -File -ErrorAction SilentlyContinue)
        $ui['TxtUpdateStatus'].Text = "$($beside.Count) archive(s) in engine-parts. The button checks each one and unpacks them into qemu if they are all good."
    }

    function Show-About {
        $ui['TxtAboutBody'].Text = (@(
            ([string]$brand['Name'] + ' ' + [string]$brand['Version'] + ' - ' + [string]$brand['Tagline']),
            '',
            'It starts Android in a portable emulator, lists the APKs in the apks folder, and opens one in the Android window.',
            '',
            'What it does not do: it does not put an app in its own Windows window yet, and it cannot make software emulation fast.',
            '',
            'The emulator is QEMU, free software under the GNU General Public License version 2, started as a separate program. Its licence texts travel inside the archives in engine-parts. This app itself is MIT.',
            '',
            'This window has not been run on Windows before, so treat the first run as a test.'
        ) -join "`r`n")
    }

    function Show-Footer {
        $engine = Get-EngineState -Root $Root
        $settings = Get-Settings -Root $Root
        if ($engine -eq 'ready') {
            $ui['TxtFooterEngine'].Text = 'in place'
            $ui['SideEngineState'].Text = 'Ready'
            $ui['SideDot'].Fill = (New-Brush '#2FA36B')
        } elseif ($engine -eq 'partial') {
            $ui['TxtFooterEngine'].Text = 'half unpacked'
            $ui['SideEngineState'].Text = 'Incomplete'
            $ui['SideDot'].Fill = (New-Brush '#E0B341')
        } else {
            $ui['TxtFooterEngine'].Text = 'not installed'
            $ui['SideEngineState'].Text = 'Not installed'
            $ui['SideDot'].Fill = (New-Brush '#E0574A')
        }

        $image = [string]$settings['iso']
        if ($image -eq '') { $ui['TxtFooterImage'].Text = 'not set' }
        else { $ui['TxtFooterImage'].Text = [System.IO.Path]::GetFileName($image) }

        $ui['TxtFooterMode'].Text = 'software'
        if ($state.GuestBooted) { $ui['TxtFooterGuest'].Text = '   Android is running and reachable' }
        elseif ($state.GuestRunning) { $ui['TxtFooterGuest'].Text = '   Android is starting' }
        else { $ui['TxtFooterGuest'].Text = '   Android is not running' }
    }

    function Show-GuestState {
        $answer = Invoke-Engine -Root $Root -Arguments @('-Status') -TimeoutSec 30
        $state.GuestRunning = $false
        $state.GuestBooted = $false
        if ($answer.Ok -and $answer.Data) {
            $state.GuestRunning = [bool]$answer.Data.running
            $state.GuestBooted = [bool]$answer.Data.booted
        }
        if ($state.GuestBooted -or $state.GuestRunning) { $ui['BtnStartAndroid'].Content = 'Stop Android' }
        else { $ui['BtnStartAndroid'].Content = 'Start Android' }
        $ui['BtnStartAndroid'].IsEnabled = $true
    }

    function Show-Store {
        $catalogue = @(Get-StoreCatalogue -Root $Root)
        if ($catalogue.Count -eq 0) {
            $ui['TxtStoreStatus'].Text = 'No catalogue yet. Press Load the catalogue once; it is about 18 MB and takes a minute.'
            return
        }
        $ui['TxtStoreStatus'].Text = "$($catalogue.Count) apps in the catalogue. Type a name and press Search."
    }

    function Search-Store {
        $catalogue = @(Get-StoreCatalogue -Root $Root)
        if ($catalogue.Count -eq 0) {
            $ui['TxtStoreStatus'].Text = 'No catalogue yet. Press Load the catalogue first.'
            return
        }
        $query = $ui['TxtStoreSearch'].Text
        if ($query.Trim() -eq '') { $ui['TxtStoreStatus'].Text = 'Type part of an app name first.'; return }

        $found = @(Find-StoreApp -Catalogue $catalogue -Query $query)
        $rows = New-Object System.Collections.Generic.List[object]
        foreach ($entry in $found) {
            $sizeText = '-'
            if ([int64]$entry.size -gt 0) { $sizeText = Format-Size -Mb ([math]::Round($entry.size / 1MB, 1)) }
            $rows.Add([pscustomobject]@{
                StoreName = [string]$entry.name
                StoreVersion = [string]$entry.versionName
                StoreSize = $sizeText
                StoreState = (Get-StoreEntryState -Entry $entry)
                Package = [string]$entry.package
                Entry = $entry
            })
        }
        $state.StoreRows = $rows
        $ui['StoreResults'].ItemsSource = $rows
        if ($rows.Count -eq 0) { $ui['TxtStoreStatus'].Text = "Nothing matched '$query'." }
        else { $ui['TxtStoreStatus'].Text = "$($rows.Count) match(es) for '$query'." }
    }

    function Load-StoreCatalogue {
        $ui['BtnStoreImport'].IsEnabled = $false
        $report = {
            param($line)
            $ui['TxtStoreStatus'].Text = $line
            Send-Repaint
        }
        try {
            $count = Update-StoreCatalogue -Root $Root -Progress $report
            $ui['TxtStoreStatus'].Text = "Catalogue ready: $count apps. Type a name and press Search."
        } catch {
            $ui['TxtStoreStatus'].Text = $_.Exception.Message
            [System.Windows.MessageBox]::Show($_.Exception.Message, [string]$brand['Name'], 'OK', 'Warning') | Out-Null
        }
        $ui['BtnStoreImport'].IsEnabled = $true
    }

    function Install-ChosenStoreApp {
        $chosen = $ui['StoreResults'].SelectedItem
        if ($null -eq $chosen) {
            [System.Windows.MessageBox]::Show('Pick an app from the results first.', [string]$brand['Name'], 'OK', 'Information') | Out-Null
            return
        }
        $entry = $chosen.Entry
        if ([string]$entry.apkName -eq '') {
            Start-Process -FilePath ('https://f-droid.org/packages/' + $entry.package + '/')
            $ui['TxtStoreStatus'].Text = 'That app has no download in the index, so its own page was opened in the browser.'
            return
        }
        if (-not $state.GuestRunning) {
            $ui['TxtStoreStatus'].Text = 'Android is not running. Press Start Android and wait for it to finish booting, then install.'
            return
        }
        $ui['BtnStoreInstall'].IsEnabled = $false
        $report = {
            param($line)
            $ui['TxtStoreStatus'].Text = $line
            Send-Repaint
        }
        try {
            $message = Install-StoreApp -Root $Root -Entry $entry -Progress $report
            $ui['TxtStoreStatus'].Text = [string]$message
        } catch {
            $ui['TxtStoreStatus'].Text = $_.Exception.Message
            [System.Windows.MessageBox]::Show($_.Exception.Message, [string]$brand['Name'], 'OK', 'Warning') | Out-Null
        }
        $ui['BtnStoreInstall'].IsEnabled = $true
        Update-Everything
    }

    function Update-Everything {
        Show-GuestState
        Show-Tiles
        Show-Settings
        Show-Updates
        Show-Store
        Show-Footer
    }

    function Open-Chosen {
        $app = $state.Selected
        if ($null -eq $app) {
            [System.Windows.MessageBox]::Show('Pick an app tile first, then open it.', [string]$brand['Name'], 'OK', 'Information') | Out-Null
            return
        }
        if (-not $app.CanOpen) {
            [System.Windows.MessageBox]::Show([string]$app.Note, [string]$brand['Name'], 'OK', 'Information') | Out-Null
            return
        }
        if (-not $state.GuestRunning) {
            [System.Windows.MessageBox]::Show('Android is not running. Press Start Android first.', [string]$brand['Name'], 'OK', 'Information') | Out-Null
            return
        }
        $answer = Invoke-Engine -Root $Root -TimeoutSec 300 -Arguments @(
            '-Open', ('"' + $app.File + '"'), '-Package', $app.Package, '-Activity', $app.Activity)
        if (-not $answer.Ok) {
            [System.Windows.MessageBox]::Show($answer.Error, [string]$brand['Name'], 'OK', 'Warning') | Out-Null
        }
        Update-Everything
    }

    function Add-ApkFile {
        try { Add-Type -AssemblyName System.Windows.Forms -ErrorAction Stop } catch { }
        $dialog = New-Object System.Windows.Forms.OpenFileDialog
        $dialog.Title = 'Choose an Android app file'
        $dialog.Filter = 'Android apps (*.apk)|*.apk|All files (*.*)|*.*'
        $dialog.Multiselect = $true
        if ($dialog.ShowDialog() -ne 'OK') { return }

        $target = Join-Path $Root 'apks'
        New-Item -ItemType Directory -Path $target -Force | Out-Null
        $copied = 0
        foreach ($file in $dialog.FileNames) {
            try {
                Copy-Item -LiteralPath $file -Destination (Join-Path $target (Split-Path -Leaf $file)) -Force
                $copied++
            } catch {
                [System.Windows.MessageBox]::Show(('Could not copy ' + $file + ': ' + $_.Exception.Message), [string]$brand['Name'], 'OK', 'Warning') | Out-Null
            }
        }
        if ($copied -gt 0) { Update-Everything }
    }

    function Start-Or-Stop {
        if ($state.GuestRunning) {
            $answer = Invoke-Engine -Root $Root -Arguments @('-Stop') -TimeoutSec 60
            if (-not $answer.Ok) {
                [System.Windows.MessageBox]::Show($answer.Error, [string]$brand['Name'], 'OK', 'Warning') | Out-Null
            }
        } else {
            $answer = Invoke-Engine -Root $Root -Arguments @('-Boot') -TimeoutSec 120
            if (-not $answer.Ok) {
                [System.Windows.MessageBox]::Show($answer.Error, [string]$brand['Name'], 'OK', 'Warning') | Out-Null
            }
        }
        Update-Everything
    }

    function Get-Engine {
        $ui['BtnCheckEngine'].IsEnabled = $false
        $report = {
            param($line)
            $ui['TxtUpdateStatus'].Text = $line
            Send-Repaint
        }
        try {
            [void](Install-Engine -Root $Root -Progress $report)
            $ui['TxtUpdateStatus'].Text = 'The engine is ready.'
        } catch {
            $ui['TxtUpdateStatus'].Text = $_.Exception.Message
            [System.Windows.MessageBox]::Show($_.Exception.Message, [string]$brand['Name'], 'OK', 'Warning') | Out-Null
        }
        $ui['BtnCheckEngine'].IsEnabled = $true
        Update-Everything
    }

    function Save-SettingsFromView {
        try {
            [void](Save-Settings -Root $Root -Memory $ui['TxtMemory'].Text -Cores $ui['TxtCores'].Text -Port $ui['TxtPort'].Text)
            $ui['TxtSettingsStatus'].Text = 'Saved to engine\config.txt. The next start of Android uses these.'
            Show-Footer
        } catch {
            $ui['TxtSettingsStatus'].Text = $_.Exception.Message
        }
    }

    $ui['NavApps'].Add_Click({ Select-Nav 'NavApps' })
    $ui['NavStore'].Add_Click({ Select-Nav 'NavStore'; Show-Store })
    $ui['BtnStoreSearch'].Add_Click({ Search-Store })
    $ui['BtnStoreImport'].Add_Click({ Load-StoreCatalogue })
    $ui['BtnStoreInstall'].Add_Click({ Install-ChosenStoreApp })
    $ui['TxtStoreSearch'].Add_KeyDown({
        param($sender, $eventArgs)
        if ($eventArgs.Key -eq 'Return') { Search-Store }
    })
    $ui['NavSettings'].Add_Click({ Select-Nav 'NavSettings'; Show-Settings })
    $ui['NavUpdates'].Add_Click({ Select-Nav 'NavUpdates'; Show-Updates })
    $ui['NavAbout'].Add_Click({ Select-Nav 'NavAbout'; Show-About })
    $ui['BtnAddApk'].Add_Click({ Add-ApkFile })
    $ui['BtnStartAndroid'].Add_Click({ Start-Or-Stop })
    $ui['BtnSaveSettings'].Add_Click({ Save-SettingsFromView })
    $ui['BtnCheckEngine'].Add_Click({ Get-Engine })
    $ui['BtnRepo'].Add_Click({ Start-Process -FilePath $repoUrl })

    $window.Add_Loaded({
        Select-Nav 'NavApps'
        Update-Everything
    })

    [void]$window.ShowDialog()
    exit 0
} catch {
    $detail = $_.Exception.Message
    if ($_.ScriptStackTrace) { $detail = $detail + "`r`n`r`n" + $_.ScriptStackTrace }
    Write-Crash ("The window could not start.`r`n`r`n" + $detail)
    exit 1
}
