# Main.ps1 - the window. Second implementation.
#
# Written from Microsoft's WPF and PowerShell documentation: XamlReader for the layout,
# FindName to reach the controls, one handler table for the buttons, and a dispatcher
# pump so the window can repaint while a download is running on the same thread.
#
# All decisions live in Core.ps1 and every action goes through engine\start-guest.ps1.

param([string]$Root = '')

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
if ($Root -eq '') { $Root = Split-Path -Parent $here }
$Root = (Resolve-Path -LiteralPath $Root).Path
$crashLog = Join-Path $Root 'droiddock-error.log'

# ---- the console goes away first, before anything can go wrong ---------------
$signature = @'
[DllImport("kernel32.dll")] public static extern IntPtr GetConsoleWindow();
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
'@
try {
    Add-Type -Namespace DroidDockNative -Name Console -MemberDefinition $signature -ErrorAction Stop
    $console = [DroidDockNative.Console]::GetConsoleWindow()
    if ($console -ne [IntPtr]::Zero) { [void][DroidDockNative.Console]::ShowWindow($console, 0) }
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

    $layout = Get-Content -LiteralPath (Join-Path $here 'MainWindow.xaml') -Raw
    $layout = $layout.Replace('@@NAME@@', [string]$brand['Name'])
    $layout = $layout.Replace('@@TAGLINE@@', [string]$brand['Tagline'])
    $layout = $layout.Replace('@@VERSION@@', [string]$brand['Version'])
    $window = [System.Windows.Markup.XamlReader]::Parse($layout)

    $names = @('HeadTitle', 'HeadNote', 'HeadVersion', 'StatusLine', 'GuestState',
               'SideStart', 'SideStop', 'SideEngine', 'SideEngineNote', 'IssueList',
               'SideCheck', 'LogView', 'ToolRefresh', 'ToolOpen', 'ToolFolder', 'AppGrid')
    $ui = @{}
    foreach ($name in $names) {
        $ui[$name] = $window.FindName($name)
        if ($null -eq $ui[$name]) { throw "The window is missing the control named $name." }
    }

    $state = @{ Items = @(); Apps = @() }

    function Send-Repaint {
        [void][System.Windows.Threading.Dispatcher]::CurrentDispatcher.Invoke(
            [System.Windows.Threading.DispatcherPriority]::Background, [action]{})
    }

    function Write-Log {
        param([string]$Line)
        $stamp = (Get-Date).ToString('HH:mm:ss')
        $old = $ui['LogView'].Text
        if ($old -eq '') { $ui['LogView'].Text = "$stamp  $Line" }
        else { $ui['LogView'].Text = $old + "`r`n" + "$stamp  $Line" }
        $ui['LogView'].ScrollToEnd()
    }

    function Set-Status {
        param([string]$Line)
        $ui['StatusLine'].Text = $Line
    }

    function Show-Apps {
        $found = @(Get-AppList -Root $Root)
        $rows = New-Object System.Collections.Generic.List[object]
        foreach ($app in $found) {
            $ready = 'no'
            if ($app.CanOpen) { $ready = 'yes' }
            $rows.Add([pscustomobject]@{
                AppName = $app.Label
                AppPackage = $app.Package
                AppSize = (Format-Size -Mb $app.SizeMb)
                AppReady = $ready
                CanOpen = $app.CanOpen
                Activity = $app.Activity
                File = $app.File
                Note = $app.Note
            })
        }
        $state.Apps = $found
        $ui['AppGrid'].ItemsSource = $rows
        $ui['ToolOpen'].IsEnabled = $false
        if ($found.Count -eq 0) { Write-Log ('No .apk files in ' + (Join-Path $Root 'apks') + '.') }
        else { Write-Log ("$($found.Count) app file(s) found.") }
    }

    function Show-Preflight {
        $state.Items = @(Get-Preflight -Root $Root)
        $lines = @(Get-ProblemLines -Items $state.Items)
        if ($lines.Count -eq 0) { $ui['IssueList'].Text = 'Nothing. Everything Android needs is in this folder.' }
        else { $ui['IssueList'].Text = ($lines -join "`r`n") }
        Set-Status (Get-StatusLine -Items $state.Items -AppCount $state.Apps.Count)
        $ui['SideStart'].IsEnabled = (Test-ReadyToBoot -Items $state.Items)
    }

    function Show-Guest {
        if ((Get-EngineState -Root $Root) -eq 'ready') { $ui['SideEngine'].Visibility = 'Collapsed' }
        else { $ui['SideEngine'].Visibility = 'Visible' }

        $answer = Invoke-Engine -Root $Root -Arguments @('-Status') -TimeoutSec 30
        if (-not $answer.Ok) {
            $ui['GuestState'].Text = 'I could not ask the engine about Android: ' + $answer.Error
            $ui['SideStart'].IsEnabled = $false
            $ui['SideStop'].IsEnabled = $false
            return
        }
        if ($answer.Data.booted) {
            $ui['GuestState'].Text = 'Running and reachable. Apps can be installed and opened.'
            $ui['SideStart'].IsEnabled = $false
            $ui['SideStop'].IsEnabled = $true
        } elseif ($answer.Data.running) {
            $ui['GuestState'].Text = 'Running, still starting up. The first boot takes several minutes.'
            $ui['SideStart'].IsEnabled = $false
            $ui['SideStop'].IsEnabled = $true
        } else {
            $ui['GuestState'].Text = 'Not running.'
            $ui['SideStart'].IsEnabled = (Test-ReadyToBoot -Items $state.Items)
            $ui['SideStop'].IsEnabled = $false
        }
    }

    function Update-All {
        Show-Preflight
        Show-Apps
        Show-Guest
    }

    function Open-Chosen {
        $chosen = $ui['AppGrid'].SelectedItem
        if ($null -eq $chosen) { return }
        if (-not $chosen.CanOpen) {
            [System.Windows.MessageBox]::Show([string]$chosen.Note, [string]$brand['Name'], 'OK', 'Information') | Out-Null
            return
        }
        Set-Status ('Opening ' + $chosen.AppName + ' in the Android window...')
        $answer = Invoke-Engine -Root $Root -TimeoutSec 300 -Arguments @(
            '-Open', ('"' + $chosen.File + '"'), '-Package', $chosen.AppPackage, '-Activity', $chosen.Activity)
        if ($answer.Ok) {
            Write-Log ('Opened ' + $chosen.AppName + '.')
            Set-Status ($chosen.AppName + ' is open in the Android window.')
        } else {
            Write-Log ('Could not open ' + $chosen.AppName + ': ' + $answer.Error)
            Set-Status ('Could not open ' + $chosen.AppName + '.')
            [System.Windows.MessageBox]::Show($answer.Error, [string]$brand['Name'], 'OK', 'Warning') | Out-Null
        }
        Show-Guest
    }

    function Start-Android {
        Set-Status 'Starting Android. The first boot takes several minutes.'
        Write-Log 'Asking the engine to start Android.'
        $answer = Invoke-Engine -Root $Root -Arguments @('-Boot') -TimeoutSec 120
        if ($answer.Ok) {
            Write-Log ([string]$answer.Data.message)
            Set-Status 'Android is starting. A separate black window shows its screen.'
        } else {
            Write-Log ('Could not start Android: ' + $answer.Error)
            Set-Status 'Android did not start.'
            [System.Windows.MessageBox]::Show($answer.Error, [string]$brand['Name'], 'OK', 'Warning') | Out-Null
        }
        Show-Guest
    }

    function Stop-Android {
        $answer = Invoke-Engine -Root $Root -Arguments @('-Stop') -TimeoutSec 60
        if ($answer.Ok) { Write-Log ([string]$answer.Data.message) }
        else { Write-Log ('Could not stop Android: ' + $answer.Error) }
        Show-Guest
    }

    function Get-Engine {
        $ui['SideEngine'].IsEnabled = $false
        $ui['SideStart'].IsEnabled = $false
        Set-Status 'Fetching the engine. This is about 42 MB and happens once.'
        Write-Log 'Looking for the engine archives.'
        $report = {
            param($line)
            $ui['SideEngineNote'].Text = $line
            Set-Status $line
            Send-Repaint
        }
        try {
            [void](Install-Engine -Root $Root -Progress $report)
            Write-Log 'The engine is ready.'
            Set-Status 'The engine is ready. Press Start Android.'
            $ui['SideEngineNote'].Text = 'The engine is ready.'
        } catch {
            $ui['SideEngineNote'].Text = $_.Exception.Message
            Write-Log ('The engine is not ready: ' + $_.Exception.Message)
            Set-Status 'The engine was not fetched.'
            [System.Windows.MessageBox]::Show($_.Exception.Message, [string]$brand['Name'], 'OK', 'Warning') | Out-Null
        }
        $ui['SideEngine'].IsEnabled = $true
        Update-All
    }

    $buttons = @{
        ToolRefresh = { Update-All }
        SideCheck   = { Show-Preflight; Show-Guest }
        ToolOpen    = { Open-Chosen }
        SideStart   = { Start-Android }
        SideStop    = { Stop-Android }
        SideEngine  = { Get-Engine }
        ToolFolder  = { Start-Process -FilePath 'explorer.exe' -ArgumentList ('"' + $Root + '"') }
    }
    foreach ($name in $buttons.Keys) { $ui[$name].Add_Click($buttons[$name]) }

    $ui['AppGrid'].Add_SelectionChanged({
        $chosen = $ui['AppGrid'].SelectedItem
        if ($null -ne $chosen -and $chosen.CanOpen) { $ui['ToolOpen'].IsEnabled = $true }
        else { $ui['ToolOpen'].IsEnabled = $false }
    })
    $ui['AppGrid'].Add_MouseDoubleClick({ Open-Chosen })

    $window.Add_Loaded({
        Write-Log ('Started from ' + $Root)
        Update-All
    })

    [void]$window.ShowDialog()
    exit 0
} catch {
    $detail = $_.Exception.Message
    if ($_.ScriptStackTrace) { $detail = $detail + "`r`n`r`n" + $_.ScriptStackTrace }
    Write-Crash ("The window could not start.`r`n`r`n" + $detail)
    exit 1
}
