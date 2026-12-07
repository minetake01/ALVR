# Reverts quest-setup.ps1.
param([int]$HostPort = 8720, [string]$Serial)

if (-not $Serial) {
    $Serial = adb devices | Select-Object -Skip 1 |
        Where-Object { $_ -match "^(\S+)\tdevice$" -and $_ -notmatch "^emulator-" } |
        ForEach-Object { ($_ -split "\t")[0] } | Select-Object -First 1
}
if ($Serial) { $env:ANDROID_SERIAL = $Serial }

adb forward --remove tcp:$HostPort 2>$null
adb shell setprop debug.oculus.experimentalEnabled 0
adb shell setprop debug.meta_xr_operator.request_capture_permission 0
adb shell am broadcast -a com.oculus.vrpowermanager.automation_disable | Out-Null
Write-Host "Quest automation settings reverted."
