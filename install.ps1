# DeskLink One-Click Windows Installer
# Usage: irm https://raw.githubusercontent.com/Amr603241/DeskLink/main/install.ps1 | iex

$ErrorActionPreference = "Stop"
$InstallDir = Join-Path $env:LOCALAPPDATA "DeskLink"
$ExePath = Join-Path $InstallDir "DeskLink.exe"
$DownloadUrl = "https://github.com/Amr603241/DeskLink/releases/latest/download/DeskLink.exe"

Write-Host ""
Write-Host "========================================" -ForegroundColor Red
Write-Host "   DeskLink - Windows Auto Installer    " -ForegroundColor White
Write-Host "========================================" -ForegroundColor Red
Write-Host ""

# Stop running instance if any
Get-Process -Name "DeskLink" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 300

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

Write-Host "[1/4] Downloading latest DeskLink.exe..." -ForegroundColor Cyan
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
Invoke-WebRequest -Uri $DownloadUrl -OutFile $ExePath -UseBasicParsing

Write-Host "[2/4] Creating Desktop & Start Menu shortcuts..." -ForegroundColor Cyan
$ws = New-Object -ComObject WScript.Shell
$desktopLink = Join-Path ([Environment]::GetFolderPath("Desktop")) "DeskLink.lnk"
$startLink = Join-Path ([Environment]::GetFolderPath("Programs")) "DeskLink.lnk"
foreach ($lnkPath in @($desktopLink, $startLink)) {
    $sc = $ws.CreateShortcut($lnkPath)
    $sc.TargetPath = $ExePath
    $sc.IconLocation = "$ExePath,0"
    $sc.WorkingDirectory = $InstallDir
    $sc.Save()
}

Write-Host "[3/4] Registering DeskLink in Windows Apps..." -ForegroundColor Cyan
$regPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\DeskLink"
New-Item -Path $regPath -Force | Out-Null
Set-ItemProperty -Path $regPath -Name "DisplayName" -Value "DeskLink"
Set-ItemProperty -Path $regPath -Name "Publisher" -Value "DeskLink"
Set-ItemProperty -Path $regPath -Name "DisplayIcon" -Value "$ExePath,0"
Set-ItemProperty -Path $regPath -Name "InstallLocation" -Value $InstallDir
Set-ItemProperty -Path $regPath -Name "UninstallString" -Value "`"$ExePath`" --uninstall"
Set-ItemProperty -Path $regPath -Name "NoModify" -Value 1 -Type DWord
Set-ItemProperty -Path $regPath -Name "NoRepair" -Value 1 -Type DWord

Write-Host "[4/4] Configuring Firewall (if permitted)..." -ForegroundColor Cyan
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if ($isAdmin) {
    netsh advfirewall firewall add rule name="DeskLink Signaling TCP" dir=in action=allow protocol=TCP localport=9000 | Out-Null
    netsh advfirewall firewall add rule name="DeskLink LAN Discovery UDP" dir=in action=allow protocol=UDP localport=9001 | Out-Null
}

Write-Host ""
Write-Host "DeskLink installed successfully to: $ExePath" -ForegroundColor Green
Write-Host "Launching DeskLink..." -ForegroundColor Green
Start-Process -FilePath $ExePath
