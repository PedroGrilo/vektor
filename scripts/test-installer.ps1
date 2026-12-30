# Installs, updates and removes both editions on a real Windows, in a folder that is
# not Program Files, and checks what the setups leave behind. Needs administrator
# rights and changes the PC: meant for CI, right after the installers are built.
param([string]$Setup, [string]$LiteSetup, [string]$LitePortable)
$ErrorActionPreference = "Stop"

function Check($what, $ok) {
  if (-not $ok) { throw "FAILED: $what" }
  Write-Host "ok: $what"
}
function Run($exe, $arguments) {
  # /D= (the folder) must come last and without quotes, even with spaces in it.
  $p = Start-Process -FilePath $exe -ArgumentList $arguments -Wait -PassThru
  if ($p.ExitCode -ne 0) { throw "$exe $arguments ended with $($p.ExitCode)" }
}
function Service($name) { Get-CimInstance Win32_Service -Filter "Name='$name'" }
function Uninstall($dir) {
  # NSIS copies the uninstaller elsewhere and returns at once; _?= makes it wait.
  Run "$dir\uninstall.exe" "/S _?=$dir"
}
function CheckRunsFromCopy($name) {
  $s = Service $name
  Check "$name is running" ($s.State -eq "Running")
  Check "$name runs from Program Files ($($s.PathName))" ($s.PathName -like "*$env:ProgramFiles\$name\$name.exe*")
}
function CheckGone($name) {
  Check "$name is gone" ($null -eq (Service $name))
  Check "the copy $name ran from is gone" (-not (Test-Path "$env:ProgramFiles\$name"))
}

Write-Host "--- Vektor Lite, setup"
$dir = "C:\Outra pasta\Vektor Lite"
Run $LiteSetup "/S /D=$dir"
Check "installed in the chosen folder" (Test-Path "$dir\vektor.exe")
CheckRunsFromCopy "VektorLiteMemory"
Run $LiteSetup "/S"
CheckRunsFromCopy "VektorLiteMemory"
Uninstall $dir
CheckGone "VektorLiteMemory"

Write-Host "--- Vektor Lite, portable"
Run $LitePortable "--install-memory-service"
CheckRunsFromCopy "VektorLiteMemory"
Run $LitePortable "--uninstall-memory-service"
CheckGone "VektorLiteMemory"

Write-Host "--- Vektor, setup"
$dir = "C:\Outra pasta\Vektor"
New-Item -ItemType Directory -Force "$env:ProgramData\Vektor" | Out-Null
'{"autostart":true}' | Set-Content -Encoding ascii "$env:ProgramData\Vektor\settings.json"
Run $Setup "/S /D=$dir"
$task = Get-ScheduledTask -TaskName Vektor
Check "autostart opens this copy" ($task.Actions[0].Execute -eq "$dir\vektor.exe")
Check "autostart never stops Vektor" ($task.Settings.ExecutionTimeLimit -eq "PT0S" -and -not $task.Settings.StopIfGoingOnBatteries)
Check "autostart works on battery, at normal priority" (-not $task.Settings.DisallowStartIfOnBatteries -and $task.Settings.Priority -eq 5)
Check "no memory service unless asked for" ($null -eq (Service "VektorMemory"))
Run "$dir\vektor.exe" "--install-memory-service"
CheckRunsFromCopy "VektorMemory"
Run $Setup "/S"
CheckRunsFromCopy "VektorMemory"
Uninstall $dir
CheckGone "VektorMemory"
Check "autostart is gone" ($null -eq (Get-ScheduledTask -TaskName Vektor -ErrorAction SilentlyContinue))
Run $Setup "/S /D=$env:ProgramFiles\Vektor"
$s = Service "VektorMemory"
Check "a newer setup brings the service back, from Vektor itself" ($s.State -eq "Running" -and $s.PathName -like "*$env:ProgramFiles\Vektor\vektor.exe*")
Uninstall "$env:ProgramFiles\Vektor"
Write-Host "All good."
