# Tries the installed app on the build server: every page and every command, for real.
$ErrorActionPreference = "Continue"
$work = "C:\teste"
New-Item -ItemType Directory -Force $work | Out-Null
Get-CimInstance Win32_OperatingSystem | Format-List Caption, Version, BuildNumber, OSArchitecture
query session
Get-Process explorer -ErrorAction SilentlyContinue | Format-Table Id, SessionId
whoami /groups | Select-String "Label|Administrators"

$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
Copy-Item "$PSScriptRoot\jogo.cpp", "$PSScriptRoot\try.mjs" $work
Set-Location $work
cmd /c "`"$vs\VC\Auxiliary\Build\vcvars64.bat`" >nul && cl /nologo /O2 /EHsc jogo.cpp /Fe:jogo.exe"
npm init -y | Out-Null
npm install --no-audit --no-fund puppeteer-core 2>&1 | Select-Object -Last 1

$setup = (Resolve-Path "$env:GITHUB_WORKSPACE\setup\*-setup.exe").Path

function State($when) {
  $s = Get-CimInstance Win32_Service -Filter "Name='VektorMemory'"
  $t = Get-ScheduledTask -TaskName Vektor -ErrorAction SilentlyContinue
  "${when}: service $($s.State) $($s.PathName) | task $($t.Actions.Execute) $($t.Actions.Arguments) limit $($t.Settings.ExecutionTimeLimit) priority $($t.Settings.Priority) battery $($t.Settings.DisallowStartIfOnBatteries)/$($t.Settings.StopIfGoingOnBatteries) level $($t.Principal.RunLevel) | journal $((Get-Content C:\ProgramData\Vektor\journal.json -Raw -ErrorAction SilentlyContinue) -replace '\s+', '')"
}
if ($env:UPGRADE) {
  Write-Host "######## atualizar da 1.7.0"
  Invoke-WebRequest "https://github.com/PedroGrilo/vektor/releases/download/v1.7.0/Vektor_1.7.0_x64-setup.exe" -OutFile old.exe
  foreach ($way in "por cima", "desinstalando primeiro") {
    Start-Process (Resolve-Path old.exe).Path "/S" -Wait
    New-Item -ItemType Directory -Force C:\ProgramData\Vektor | Out-Null
    '{"autostart":true,"startMinimized":true,"closeToTray":true,"autoUpdate":true}' | Set-Content -Encoding ascii C:\ProgramData\Vektor\settings.json
    schtasks /Create /TN Vektor /TR "\`"C:\Program Files\Vektor\vektor.exe\`" --minimized" /SC ONLOGON /RL HIGHEST /F | Out-Null
    Start-Process "C:\Program Files\Vektor\vektor.exe" "--install-memory-service" -Wait
    Start-Sleep 2
    State "1.7.0 ($way)"
    # The page of a newer setup offers to uninstall the old version first, and that is its default.
    if ($way -ne "por cima") { Start-Process "C:\Program Files\Vektor\uninstall.exe" "/S _?=C:\Program Files\Vektor" -Wait; State "sem a 1.7.0" }
    Start-Process $setup "/S" -Wait
    Start-Sleep 2
    State "nova ($way)"
    Start-Process "C:\Program Files\Vektor\uninstall.exe" "/S _?=C:\Program Files\Vektor" -Wait
    State "tudo desinstalado"
    Remove-Item -Recurse -Force C:\ProgramData\Vektor
  }
}
if ($env:TRY_PORTABLE) {
  Write-Host "######## Lite portátil"
  $lite = (Resolve-Path "$env:GITHUB_WORKSPACE\lite\*_portable.exe").Path
  New-Item -Force "HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments" | Out-Null
  Set-ItemProperty "HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments" (Split-Path $lite -Leaf) "--remote-debugging-port=9223 --remote-allow-origins=*"
  Start-Process $lite
  $env:PORT = "9223"; $all = $env:TRY; $env:TRY = "portatil"
  node try.mjs
  Remove-Item env:PORT; $env:TRY = $all
  Get-Process | Where-Object Path -eq $lite | Stop-Process -Force
}

Start-Process $setup "/S" -Wait
# Vektor runs as administrator, where only the machine-wide policy can add browser arguments.
$policy = "HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments"
if (-not (Test-Path $policy)) { New-Item -Force $policy | Out-Null }
Set-ItemProperty $policy "vektor.exe" "--remote-debugging-port=9222 --remote-allow-origins=*"
foreach ($k in "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}", "HKCU:\Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}") {
  "WebView2 $((Get-ItemProperty $k -ErrorAction SilentlyContinue).pv) in $k"
}
function Photo($name) {
  powershell.exe -NoProfile -Command {
    param($name)
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    [System.Drawing.Graphics]::FromImage($bmp).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
    $m = New-Object System.IO.MemoryStream
    $bmp.Save($m, [System.Drawing.Imaging.ImageFormat]::Jpeg)
    $t = [Convert]::ToBase64String($m.ToArray())
    for ($i = 0; $i * 4000 -lt $t.Length; $i++) { "IMG|$name|$i|" + $t.Substring($i * 4000, [Math]::Min(4000, $t.Length - $i * 4000)) }
  } -args $name
}
Start-Process "$env:ProgramFiles\Vektor\vektor.exe"
Start-Sleep 8
Get-Process vektor, msedgewebview2 -ErrorAction SilentlyContinue | Format-Table Id, ProcessName, MainWindowTitle, Responding, StartTime
Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Select-Object -First 1 -ExpandProperty CommandLine
Photo "ecra"
node try.mjs
Write-Host "try.mjs ended with $LASTEXITCODE"
Photo "ecra-no-fim"
Get-WinEvent -FilterHashtable @{ LogName = "Application"; ProviderName = "Application Error"; StartTime = (Get-Date).AddMinutes(-30) } -ErrorAction SilentlyContinue |
  ForEach-Object { "--- crash: " + ($_.Message -split "`n" | Select-Object -First 6 | Out-String) }
exit 0
