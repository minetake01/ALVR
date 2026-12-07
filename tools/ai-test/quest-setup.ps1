# Prepares a USB-connected Quest for AI-driven testing with Meta XR Operator.
# Device settings below do not survive a reboot; re-run after the headset restarts.
#
#   .\tools\ai-test\quest-setup.ps1                # setup only
#   .\tools\ai-test\quest-setup.ps1 -Install       # also install build\alvr_client_android\alvr_client_android_xr_operator.apk
#   .\tools\ai-test\quest-setup.ps1 -Install -Launch
param(
    [switch]$Install,
    [switch]$Launch,
    [string]$Apk = "$PSScriptRoot\..\..\build\alvr_client_android\alvr_client_android_xr_operator.apk",
    [string]$Package = "alvr.client.dev",
    [int]$HostPort = 8720,
    [string]$Serial
)
$ErrorActionPreference = "Stop"

if (-not $Serial) {
    # Pick the first authorized non-emulator device so a running Android emulator does not
    # make every adb call fail with "more than one device".
    $Serial = adb devices | Select-Object -Skip 1 |
        Where-Object { $_ -match "^(\S+)\tdevice$" -and $_ -notmatch "^emulator-" } |
        ForEach-Object { ($_ -split "\t")[0] } | Select-Object -First 1
}
if (-not $Serial) { throw "No authorized adb device. Connect the Quest via USB and accept the debugging prompt." }
$env:ANDROID_SERIAL = $Serial  # adb uses this for every command below
Write-Host "Using device $Serial"

if ($Install) {
    if (-not (Test-Path $Apk)) { throw "APK not found: $Apk (run: cargo xtask build-client --xr-operator)" }
    adb install -r -g $Apk
}

# Full Meta XR Operator tool set (controller / pose automation) on Horizon OS v205+
adb shell setprop debug.oculus.experimentalEnabled 1
# Ask for the screen-capture (MediaProjection) consent at app start instead of on first capture
adb shell setprop debug.meta_xr_operator.request_capture_permission 1
# Keep the runtime awake while the headset is off-face (the sensor is also taped)
adb shell am broadcast -a com.oculus.vrpowermanager.prox_close | Out-Null
# Forward the on-device MCP server to the host
adb forward tcp:$HostPort tcp:8720

if ($Launch) {
    adb shell am force-stop $Package
    adb shell monkey -p $Package -c android.intent.category.LAUNCHER 1 | Out-Null
}

Write-Host "Quest ready. MCP endpoint: http://127.0.0.1:$HostPort/sse (federated through the metavr MCP server)."
Write-Host "Approve the screen-capture dialog in the headset once after each app launch if it appears."
