' Same as Start-DroidDock.cmd but with no console window at all, not even for a moment.
' Use this one if the .cmd flashes a black window you do not want to see.
Dim sh, base, ps, cmd
Set sh = CreateObject("WScript.Shell")
base = Left(WScript.ScriptFullName, InStrRev(WScript.ScriptFullName, "\"))
ps = sh.ExpandEnvironmentStrings("%SystemRoot%") & "\System32\WindowsPowerShell\v1.0\powershell.exe"
cmd = """" & ps & """ -NoProfile -STA -ExecutionPolicy Bypass -WindowStyle Hidden -File """ & base & "app\Main.ps1"" -Root """ & base & """"
sh.Run cmd, 0, False
