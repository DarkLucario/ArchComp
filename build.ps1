# ArchComp 1.0.0: build + install. Usage:  .\build.ps1          (build and install)
#                                  .\build.ps1 -NoInstall
#                                  .\build.ps1 -Test     (run archive tests first)
param([switch]$NoInstall, [switch]$Test, [switch]$Drive)
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

if (-not $env:ANDROID_NDK_HOME) {
    # newest NDK that is fully installed (has source.properties); skips partial/preview downloads
    $ndk = Get-ChildItem "$env:LOCALAPPDATA\Android\Sdk\ndk" -Directory -ErrorAction SilentlyContinue |
        Where-Object { Test-Path (Join-Path $_.FullName "source.properties") } |
        Sort-Object { [version]($_.Name -replace '[^0-9.].*$','') } -Descending | Select-Object -First 1
    if (-not $ndk) { throw "No complete Android NDK found. Install one in Android Studio: SDK Manager > SDK Tools > NDK (Side by side)." }
    $env:ANDROID_NDK_HOME = $ndk.FullName
}
Write-Host "NDK: $env:ANDROID_NDK_HOME"
# Keep developer profile paths out of native binaries and panic locations.
$archFlags = @()
if ($env:CARGO_ENCODED_RUSTFLAGS) { $archFlags += $env:CARGO_ENCODED_RUSTFLAGS.Split([char]31) }
if ($env:USERPROFILE) {
    $archFlags += "--remap-path-prefix=$($env:USERPROFILE)=/build"
    $archFlags += "--remap-path-prefix=$($env:USERPROFILE.Replace('\','/'))=/build"
}
$env:CARGO_ENCODED_RUSTFLAGS = $archFlags -join [char]31

if ($Test) { cargo test --release; if ($LASTEXITCODE) { exit 1 } }

if (-not $Drive) {
    cargo run --bin activity-bridge -- pack\classes.dex
    if ($LASTEXITCODE) { exit 1 }
}

$features = @()
if ($Drive) { $features = @("--features", "drive") }
cargo ndk -t arm64-v8a build --release --lib @features
if ($LASTEXITCODE) { exit 1 }
New-Item -ItemType Directory -Path out -Force | Out-Null
if ($Drive) {
    $gradle = if ($env:ARCHBOX_GRADLE) { $env:ARCHBOX_GRADLE } else { "gradle" }
    python pack\build_apk.py --prepare-android target\aarch64-linux-android\release\libarcbox.so out\android
    if ($LASTEXITCODE) { exit 1 }
    & $gradle -p pack/android assembleRelease
    if ($LASTEXITCODE) { exit 1 }
    $unsigned = Get-ChildItem -LiteralPath pack/android/build/outputs/apk/release -Filter "*-release-unsigned.apk" | Select-Object -First 1
    if (-not $unsigned) { throw "Gradle did not produce an unsigned release APK." }
    Copy-Item -LiteralPath $unsigned.FullName -Destination out/ArchComp.apk -Force
    python pack\build_apk.py --sign-android out\ArchComp.apk
} else {
    py -3 pack\build_apk.py target\aarch64-linux-android\release\libarcbox.so out\ArchComp.apk
}
if ($LASTEXITCODE) { exit 1 }

if (-not $NoInstall) {
    $arcAdb = Join-Path $env:LOCALAPPDATA 'Android\Sdk\platform-tools\adb.exe'
    if (Test-Path -LiteralPath $arcAdb) { & $arcAdb install -r out\ArchComp.apk }
    else { adb install -r out\ArchComp.apk }
}
