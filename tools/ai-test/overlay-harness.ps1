# Runs the ALVR overlay test harness on Meta XR Simulator with Meta XR Operator loaded.
#
# The OpenXR runtime and API layer are selected for this process only (XR_RUNTIME_JSON,
# XR_API_LAYER_PATH), so the system-wide active runtime (SteamVR) is left untouched.
#
#   .\tools\ai-test\overlay-harness.ps1            # build + launch in the background
#   .\tools\ai-test\overlay-harness.ps1 -Stop      # stop harness and simulator
#   .\tools\ai-test\overlay-harness.ps1 -Wait      # launch in the foreground (Ctrl+C to quit)
param(
    [switch]$Stop,
    [switch]$Wait,
    [switch]$NoBuild,
    [string]$Persist
)
$ErrorActionPreference = "Stop"
$repo = Resolve-Path "$PSScriptRoot\..\.."
$exe = Join-Path $repo "target\release\alvr_overlay_harness.exe"

if ($Stop) {
    Get-Process alvr_overlay_harness -ErrorAction SilentlyContinue | Stop-Process -Force
    Get-Process MetaXRSimulator -ErrorAction SilentlyContinue | Stop-Process -Force
    Write-Host "Stopped."
    return
}

$xrsim = Join-Path $env:APPDATA "metavr\tools\xrsim"
$runtimeJson = Join-Path $xrsim "meta_openxr_simulator.json"
if (-not (Test-Path $runtimeJson)) { throw "Meta XR Simulator not found. Run: metavr tools install xrsim" }

$operator = Get-ChildItem (Join-Path $env:APPDATA "metavr\tools\meta-xr-operator") -Directory |
    Where-Object { Test-Path (Join-Path $_.FullName "windows\XrApiLayer_METAX_operator.json") } |
    Sort-Object Name | Select-Object -Last 1
if (-not $operator) { throw "Meta XR Operator not found. Run: metavr tools install xroperator" }
$layerDir = Join-Path $operator.FullName "windows"

# The Rust openxr crate loads openxr_loader.dll at runtime; reuse SteamVR's copy if none is on PATH.
$loader = Get-Command openxr_loader.dll -ErrorAction SilentlyContinue
if (-not $loader) {
    $steamLoader = "C:\Program Files (x86)\Steam\steamapps\common\SteamVR\bin\win64"
    if (Test-Path "$steamLoader\openxr_loader.dll") { $env:PATH = "$steamLoader;$env:PATH" }
    else { throw "openxr_loader.dll not found; install the OpenXR SDK loader or SteamVR" }
}

if (-not $NoBuild) {
    Push-Location $repo
    try { cargo build --release -p alvr_overlay_harness; if ($LASTEXITCODE) { throw "build failed" } }
    finally { Pop-Location }
}

# The simulator window hosts the runtime UI; the app connects to it.
if (-not (Get-Process MetaXRSimulator -ErrorAction SilentlyContinue)) {
    Start-Process (Join-Path $xrsim "MetaXRSimulator.exe")
    Start-Sleep -Seconds 5
}
# The harness is an opaque VR app and uses no passthrough or scene data. The synthetic room
# renderer otherwise takes most of the GPU and drops the harness to ~5-20 fps, which makes
# short simulated button presses get missed. Select a room in the simulator UI to bring it back.
Get-Process synth_env_server -ErrorAction SilentlyContinue | Stop-Process -Force

$env:XR_RUNTIME_JSON = $runtimeJson
$env:XR_API_LAYER_PATH = $layerDir
$env:XR_ENABLE_API_LAYERS = "XR_APILAYER_METAX_operator"

$harnessArgs = @()
if ($Persist) { $harnessArgs += @("--persist", $Persist) }

if ($Wait) {
    & $exe @harnessArgs
} else {
    $log = Join-Path $repo "target\overlay_harness.log"
    $p = Start-Process $exe -ArgumentList $harnessArgs -RedirectStandardError $log -PassThru -WindowStyle Hidden
    Write-Host "Harness started (pid $($p.Id)); log: $log"
    Write-Host "MCP: Meta XR Operator on http://127.0.0.1:8720 (federated via the metavr MCP server)."
}
