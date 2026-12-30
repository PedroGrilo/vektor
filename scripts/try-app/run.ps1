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
Start-Process $setup "/S" -Wait
# Vektor runs as administrator, where only the machine-wide policy can add browser arguments.
$policy = "HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments"
New-Item -Force $policy | Out-Null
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
