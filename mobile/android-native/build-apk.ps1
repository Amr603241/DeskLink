# Builds DeskLink-android.apk from mobile/android-native + server/static/mobile.html (Single Source of Truth)
param(
    [string]$OutApk = (Join-Path (Split-Path -Parent (Split-Path -Parent $PSScriptRoot)) "target\release\DeskLink-android.apk"),
    [string]$JdkHome = $(if ($env:JAVA_HOME -and (Test-Path "$env:JAVA_HOME\bin\javac.exe")) { $env:JAVA_HOME } else { "$env:LOCALAPPDATA\DeskLinkBuild\jdk-17.0.21.1+2" }),
    [string]$SdkRoot = $(if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "$env:LOCALAPPDATA\Android\Sdk" })
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$BuildDir = Join-Path $PSScriptRoot "build"
$AssetsDir = Join-Path $BuildDir "assets"

$BtVer = (Get-ChildItem "$SdkRoot\build-tools" | Sort-Object Name -Descending | Select-Object -First 1).Name
$PlatVer = (Get-ChildItem "$SdkRoot\platforms" | Sort-Object Name -Descending | Select-Object -First 1).Name
$Bt = "$SdkRoot\build-tools\$BtVer"
$Ajar = "$SdkRoot\platforms\$PlatVer\android.jar"

$env:JAVA_HOME = $JdkHome
$env:Path = "$JdkHome\bin;$Bt;$env:Path"

New-Item -ItemType Directory -Force -Path "$BuildDir\gen","$BuildDir\classes","$BuildDir\dex",$AssetsDir,(Split-Path -Parent $OutApk) | Out-Null
Remove-Item -Recurse -Force "$BuildDir\classes\*","$BuildDir\dex\*","$BuildDir\res.zip","$BuildDir\unaligned.apk","$BuildDir\aligned.apk" -ErrorAction SilentlyContinue

# Single Source of Truth: copy server/static/mobile.html into build/assets/index.html
Copy-Item (Join-Path $RepoRoot "server\static\mobile.html") (Join-Path $AssetsDir "index.html") -Force

& "$Bt\aapt2.exe" compile --dir "$PSScriptRoot\res" -o "$BuildDir\res.zip"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

& "$Bt\aapt2.exe" link --manifest "$PSScriptRoot\AndroidManifest.xml" -I $Ajar -R "$BuildDir\res.zip" -A $AssetsDir -o "$BuildDir\unaligned.apk" --java "$BuildDir\gen"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$JavaFiles = (Get-ChildItem "$PSScriptRoot\src","$BuildDir\gen" -Recurse -Filter "*.java" | ForEach-Object { $_.FullName })
& "$JdkHome\bin\javac.exe" --release 11 -encoding UTF-8 -classpath $Ajar -d "$BuildDir\classes" $JavaFiles
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$ClassFiles = (Get-ChildItem "$BuildDir\classes" -Recurse -Filter "*.class" | ForEach-Object { $_.FullName })
& "$Bt\d8.bat" --min-api 24 --lib $Ajar --output "$BuildDir\dex" $ClassFiles
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

& "$JdkHome\bin\jar.exe" -uf "$BuildDir\unaligned.apk" -C "$BuildDir\dex" classes.dex
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

& "$Bt\zipalign.exe" -f -p 4 "$BuildDir\unaligned.apk" "$BuildDir\aligned.apk"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$Keystore = Join-Path $BuildDir "desklink.jks"
if (-not (Test-Path $Keystore)) {
    & "$JdkHome\bin\keytool.exe" -genkeypair -v -keystore $Keystore -storepass desklink -keypass desklink -alias desklink -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=DeskLink, OU=Mobile, O=DeskLink, L=Local, ST=Local, C=US"
}

& "$Bt\apksigner.bat" sign --ks $Keystore --ks-pass pass:desklink --key-pass pass:desklink --out $OutApk "$BuildDir\aligned.apk"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

& "$Bt\apksigner.bat" verify --print-certs $OutApk
Write-Host "Built APK: $OutApk" -ForegroundColor Green
