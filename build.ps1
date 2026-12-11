param(
    [string]$Sdk = "$env:USERPROFILE\AppData\Local\Android\Sdk",
    [switch]$DirectReadProbe
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location $PSScriptRoot
$buildTools = Join-Path $Sdk 'build-tools\36.0.0'
$androidJar = Join-Path $Sdk 'platforms\android-36\android.jar'
$env:ANDROID_HOME = $Sdk
if (-not $env:ANDROID_NDK_HOME) {
    $env:ANDROID_NDK_HOME = Join-Path $Sdk 'ndk\27.2.12479018'
}
if (-not $env:JAVA_HOME) {
    $env:JAVA_HOME = Split-Path (Split-Path (Get-Command java.exe).Source -Parent) -Parent
}
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=/build"
$work = Join-Path $PSScriptRoot 'build'
$manifest = 'android\AndroidManifest.xml'
$sources = @('android\MainActivity.java', 'android\RomsBatchService.java', 'android\InputStaging.java', 'android\UiStyle.java')
$target = Join-Path $PSScriptRoot 'target'
$cargoArgs = @()
$apkName = 'AutoComp.apk'
if ($DirectReadProbe) {
    $work = Join-Path $work 'direct-read-probe'
    $target = Join-Path $work 'target'
    $manifest = 'tests\direct_read\AndroidManifest.xml'
    $sources += 'tests\direct_read\DirectReadProbe.java'
    $cargoArgs += @('--features', 'direct-read-probe')
    $apkName = 'AutoComp-DirectReadProbe.apk'
}
$classes = Join-Path $work 'classes'
$dex = Join-Path $work 'dex'
New-Item -ItemType Directory -Force $work,$classes,$dex | Out-Null

cargo ndk -t arm64-v8a -P 26 build --locked --release --lib --target-dir $target @cargoArgs
$resources = @()
if (-not $DirectReadProbe) {
    & "$buildTools\aapt2.exe" compile --dir 'android\res' -o "$work\resources.zip"
    $resources += "$work\resources.zip"
}
& "$buildTools\aapt2.exe" link -o "$work\base.apk" -I $androidJar --manifest $manifest @resources
& "$env:JAVA_HOME\bin\javac.exe" --release 8 -classpath $androidJar -d $classes @sources
$classFiles = @(Get-ChildItem -LiteralPath $classes -Filter '*.class' -File -Recurse | ForEach-Object FullName)
& "$buildTools\d8.bat" --min-api 26 --lib $androidJar --output $dex @classFiles
python android\pack.py "$work\base.apk" "$dex\classes.dex" "$target\aarch64-linux-android\release\librom_compressor.so" "$work\unsigned.apk"
& "$buildTools\zipalign.exe" -f -P 16 4 "$work\unsigned.apk" "$work\aligned.apk"

$key = Join-Path $work 'debug.keystore'
if (-not (Test-Path -LiteralPath $key)) {
    & "$env:JAVA_HOME\bin\keytool.exe" -genkeypair -keystore $key -storepass android -keypass android -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 3650 -dname 'CN=Android Debug'
}
$apk = Join-Path $work $apkName
& "$buildTools\apksigner.bat" sign --ks $key --ks-pass pass:android --key-pass pass:android --out $apk "$work\aligned.apk"
& "$buildTools\apksigner.bat" verify --verbose $apk
& "$buildTools\zipalign.exe" -c -P 16 4 $apk
