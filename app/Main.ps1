# Main.ps1 - the DroidDock window. Presentation only: every decision lives in Core.ps1
# and every action goes through engine\start-guest.ps1.
#
# Started by Start-DroidDock.cmd (or .vbs) with -Root pointing at the product folder.

param([string]$Root = '')

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
if ($Root -eq '') { $Root = Split-Path -Parent $here }
$Root = (Resolve-Path -LiteralPath $Root).Path
$logPath = Join-Path $Root 'droiddock-error.log'

# ---- hide the console window as early as possible --------------------------
try {
    Add-Type -Namespace Native -Name Win -MemberDefinition @'
[DllImport("kernel32.dll")] public static extern IntPtr GetConsoleWindow();
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
'@ -ErrorAction Stop
    $h = [Native.Win]::GetConsoleWindow()
    if ($h -ne [IntPtr]::Zero) { [void][Native.Win]::ShowWindow($h, 0) }
} catch { }

try {
    Add-Type -AssemblyName PresentationFramework -ErrorAction Stop
    Add-Type -AssemblyName PresentationCore -ErrorAction Stop
} catch {
    $msg = 'This PC cannot show the window because the .NET window components are missing. Details: ' + $_.Exception.Message
    try { Add-Content -LiteralPath $logPath -Value ((Get-Date).ToString('s') + '  ' + $msg) } catch { }
    Write-Host $msg
    exit 1
}

. (Join-Path $here 'Core.ps1')

function Show-Fatal {
    param([string]$Message)
    try {
        [System.Windows.MessageBox]::Show($Message, 'DroidDock', 'OK', 'Error') | Out-Null
    } catch {
        Write-Host $Message
    }
    try { Add-Content -LiteralPath $logPath -Value ((Get-Date).ToString('s') + '  ' + $Message) } catch { }
}

try {
    $brand = Get-Branding -Root $Root

    $xamlText = Get-Content -LiteralPath (Join-Path $here 'MainWindow.xaml') -Raw
    $xamlText = $xamlText.Replace('@@NAME@@', [string]$brand['Name'])
    $xamlText = $xamlText.Replace('@@TAGLINE@@', [string]$brand['Tagline'])
    $xamlText = $xamlText.Replace('@@VERSION@@', [string]$brand['Version'])

    $window = [System.Windows.Markup.XamlReader]::Parse($xamlText)

    $ui = @{}
    foreach ($n in @('TxtTitle','TxtTagline','TxtVersion','AppList','BtnRefresh','BtnOpen','BtnFolder',
                     'TxtGuestState','BtnStart','BtnStop','ProblemBox','BtnRecheck','LogBox','TxtStatus',
                     'BtnEngine','TxtEngine')) {
        $ui[$n] = $window.FindName($n)
        if ($null -eq $ui[$n]) { throw "The window is missing the control named $n." }
    }

    $script:Items = @()
    $script:Apps = @()

    function Add-Log {
        param([string]$Text)
        $stamp = (Get-Date).ToString('HH:mm:ss')
        $old = $ui['LogBox'].Text
        $line = "$stamp  $Text"
        if ($old -eq '') { $ui['LogBox'].Text = $line } else { $ui['LogBox'].Text = $old + "`r`n" + $line }
        $ui['LogBox'].ScrollToEnd()
    }

    function Pump-Ui {
        # Lets the window redraw while a download is running on the same thread.
        [void][System.Windows.Threading.Dispatcher]::CurrentDispatcher.Invoke(
            [System.Windows.Threading.DispatcherPriority]::Background, [action]{})
    }

    function Set-Status {
        param([string]$Text)
        $ui['TxtStatus'].Text = $Text
    }

    function Update-EnginePanel {
        # The download button is only offered when there is something to download.
        if ((Get-EngineState -Root $Root) -eq 'ready') {
            $ui['BtnEngine'].Visibility = 'Collapsed'
        } else {
            $ui['BtnEngine'].Visibility = 'Visible'
        }
    }

    function Update-GuestPanel {
        Update-EnginePanel
        $r = Invoke-Engine -Root $Root -Arguments @('-Status') -TimeoutSec 30
        if ($r.Ok -and $r.Data) {
            if ($r.Data.booted) {
                $ui['TxtGuestState'].Text = 'Running and reachable. Apps can be installed and opened.'
                $ui['BtnStop'].IsEnabled = $true
                $ui['BtnStart'].IsEnabled = $false
            } elseif ($r.Data.running) {
                $ui['TxtGuestState'].Text = 'Running, still starting up. The first boot takes several minutes.'
                $ui['BtnStop'].IsEnabled = $true
                $ui['BtnStart'].IsEnabled = $false
            } else {
                $ui['TxtGuestState'].Text = 'Not running.'
                $ui['BtnStop'].IsEnabled = $false
                $ui['BtnStart'].IsEnabled = (Test-ReadyToBoot -Items $script:Items)
            }
        } else {
            $ui['TxtGuestState'].Text = 'I could not ask the engine about Android: ' + $r.Error
            $ui['BtnStart'].IsEnabled = $false
            $ui['BtnStop'].IsEnabled = $false
        }
    }

    function Update-Problems {
        $script:Items = @(Get-Preflight -Root $Root)
        $lines = @(Get-ProblemLines -Items $script:Items)
        if ($lines.Count -eq 0) {
            $ui['ProblemBox'].Text = 'Nothing. Everything Android needs is in this folder.'
        } else {
            $ui['ProblemBox'].Text = ($lines -join "`r`n")
        }
        Set-Status (Get-StatusLine -Items $script:Items -AppCount $script:Apps.Count)
        $ui['BtnStart'].IsEnabled = (Test-ReadyToBoot -Items $script:Items)
    }

    function Update-Apps {
        $list = @(Get-AppList -Root $Root)
        $view = New-Object System.Collections.Generic.List[object]
        foreach ($a in $list) {
            $ready = 'no'
            if ($a.CanOpen) { $ready = 'yes' }
            $view.Add([pscustomobject]@{
                Label     = $a.Label
                Package   = $a.Package
                SizeText  = (Format-Size -Mb $a.SizeMb)
                ReadyText = $ready
                CanOpen   = $a.CanOpen
                Activity  = $a.Activity
                File      = $a.File
                FileName  = $a.FileName
                Note      = $a.Note
            })
        }
        $script:Apps = $list
        $ui['AppList'].ItemsSource = $view
        $ui['BtnOpen'].IsEnabled = $false
        if ($list.Count -eq 0) {
            Add-Log ('No .apk files in ' + (Join-Path $Root 'apks') + '.')
        } else {
            Add-Log ("$($list.Count) app file(s) found.")
        }
    }

    function Refresh-All {
        Update-Problems
        Update-Apps
        Update-GuestPanel
    }

    function Invoke-SelectedApp {
        $sel = $ui['AppList'].SelectedItem
        if ($null -eq $sel) { return }
        if (-not $sel.CanOpen) {
            [System.Windows.MessageBox]::Show([string]$sel.Note, [string]$brand['Name'], 'OK', 'Information') | Out-Null
            return
        }
        Set-Status ('Opening ' + $sel.Label + ' in the Android window...')
        $r = Invoke-Engine -Root $Root -Arguments @('-Open', ('"' + $sel.File + '"'), '-Package', $sel.Package, '-Activity', $sel.Activity) -TimeoutSec 300
        if ($r.Ok) {
            Add-Log ('Opened ' + $sel.Label + '.')
            Set-Status ($sel.Label + ' is open in the Android window.')
        } else {
            Add-Log ('Could not open ' + $sel.Label + ': ' + $r.Error)
            Set-Status ('Could not open ' + $sel.Label + '.')
            [System.Windows.MessageBox]::Show($r.Error, [string]$brand['Name'], 'OK', 'Warning') | Out-Null
        }
        Update-GuestPanel
    }

    $ui['BtnRefresh'].Add_Click({ Refresh-All })
    $ui['BtnRecheck'].Add_Click({ Update-Problems; Update-GuestPanel })
    $ui['BtnFolder'].Add_Click({ Start-Process -FilePath 'explorer.exe' -ArgumentList ('"' + $Root + '"') })

    $ui['BtnStart'].Add_Click({
        Set-Status 'Starting Android. The first boot takes several minutes.'
        Add-Log 'Asking the engine to start Android.'
        $r = Invoke-Engine -Root $Root -Arguments @('-Boot') -TimeoutSec 120
        if ($r.Ok) {
            Add-Log ([string]$r.Data.message)
            Set-Status 'Android is starting. A separate black window shows its screen.'
        } else {
            Add-Log ('Could not start Android: ' + $r.Error)
            Set-Status 'Android did not start.'
            [System.Windows.MessageBox]::Show($r.Error, [string]$brand['Name'], 'OK', 'Warning') | Out-Null
        }
        Update-GuestPanel
    })

    $ui['BtnEngine'].Add_Click({
        $ui['BtnEngine'].IsEnabled = $false
        $ui['BtnStart'].IsEnabled = $false
        Set-Status 'Fetching the engine. This is about 42 MB and happens once.'
        Add-Log 'Fetching the engine from the release page.'
        $progress = {
            param($Message)
            $ui['TxtEngine'].Text = $Message
            Set-Status $Message
            Pump-Ui
        }
        try {
            [void](Install-Engine -Root $Root -Progress $progress)
            Add-Log 'The engine is ready.'
            Set-Status 'The engine is ready. Press Start Android.'
            $ui['TxtEngine'].Text = 'The engine is ready.'
        } catch {
            $ui['TxtEngine'].Text = $_.Exception.Message
            Add-Log ('The engine download did not finish: ' + $_.Exception.Message)
            Set-Status 'The engine was not fetched.'
            [System.Windows.MessageBox]::Show($_.Exception.Message, [string]$brand['Name'], 'OK', 'Warning') | Out-Null
        }
        $ui['BtnEngine'].IsEnabled = $true
        Refresh-All
    })

    $ui['BtnStop'].Add_Click({
        $r = Invoke-Engine -Root $Root -Arguments @('-Stop') -TimeoutSec 60
        if ($r.Ok) { Add-Log ([string]$r.Data.message) } else { Add-Log ('Could not stop Android: ' + $r.Error) }
        Update-GuestPanel
    })

    $ui['BtnOpen'].Add_Click({ Invoke-SelectedApp })
    $ui['AppList'].Add_SelectionChanged({
        $sel = $ui['AppList'].SelectedItem
        if ($null -ne $sel -and $sel.CanOpen) { $ui['BtnOpen'].IsEnabled = $true } else { $ui['BtnOpen'].IsEnabled = $false }
    })
    $ui['AppList'].Add_MouseDoubleClick({ Invoke-SelectedApp })

    $window.Add_Loaded({
        Add-Log ('Started from ' + $Root)
        Refresh-All
    })

    [void]$window.ShowDialog()
    exit 0
} catch {
    $detail = $_.Exception.Message
    if ($_.ScriptStackTrace) { $detail = $detail + "`r`n`r`n" + $_.ScriptStackTrace }
    Show-Fatal ("The window could not start.`r`n`r`n" + $detail)
    exit 1
}
