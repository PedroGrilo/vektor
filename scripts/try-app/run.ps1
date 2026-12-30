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
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9222 --remote-allow-origins=*"
Start-Process "$env:ProgramFiles\Vektor\vektor.exe"
Remove-Item env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
node try.mjs
Write-Host "try.mjs ended with $LASTEXITCODE"
Get-WinEvent -FilterHashtable @{ LogName = "Application"; ProviderName = "Application Error"; StartTime = (Get-Date).AddMinutes(-30) } -ErrorAction SilentlyContinue |
  ForEach-Object { "--- crash: " + ($_.Message -split "`n" | Select-Object -First 6 | Out-String) }
exit 0
