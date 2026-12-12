param(
    [Parameter(Mandatory = $true)][string]$ApkPath,
    [string]$DeviceSerial,
    [int]$WaitSeconds = 20
)

$ErrorActionPreference = 'Stop'
$adb = Get-Command adb -ErrorAction SilentlyContinue
if (-not $adb) {
    $sdkAdb = Join-Path $env:LOCALAPPDATA 'Android\Sdk\platform-tools\adb.exe'
    if (-not (Test-Path -LiteralPath $sdkAdb)) { throw 'adb was not found. Install Android platform-tools or add adb to PATH.' }
    $adbPath = $sdkAdb
} else {
    $adbPath = $adb.Source
}

$apk = (Resolve-Path -LiteralPath $ApkPath).Path
$adbArgs = @()
if ($DeviceSerial) { $adbArgs += @('-s', $DeviceSerial) }

& $adbPath @adbArgs get-state | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'No ready Android device is selected.' }
& $adbPath @adbArgs install -r $apk
if ($LASTEXITCODE -ne 0) { throw 'APK installation failed.' }
& $adbPath @adbArgs shell am force-stop org.archcomp.archbox
& $adbPath @adbArgs shell am start -W -n org.archcomp.archbox/.ArchBoxActivity
if ($LASTEXITCODE -ne 0) { throw 'ArchComp activity did not start.' }

$deadline = [DateTime]::UtcNow.AddSeconds($WaitSeconds)
do {
    $appProcessId = (& $adbPath @adbArgs shell pidof org.archcomp.archbox 2>$null | Out-String).Trim()
    if ($appProcessId) {
        Write-Output "ArchComp stayed running after launch (PID $appProcessId)."
        exit 0
    }
    Start-Sleep -Milliseconds 500
} while ([DateTime]::UtcNow -lt $deadline)

& $adbPath @adbArgs logcat -d -t 300
throw "ArchComp did not remain running for $WaitSeconds seconds. Recent device logs are shown above."
