# EDM Production Release Build Script
# This is the single canonical release build command for EDM.
param(
    [switch]$NoInstall
)

$ErrorActionPreference = "Stop"

Write-Host "==============================================" -ForegroundColor Cyan
Write-Host " [EDM] Starting Unified Production Release Build" -ForegroundColor Cyan
Write-Host "==============================================" -ForegroundColor Cyan

$RootDir = Split-Path -Parent $PSScriptRoot
Set-Location $RootDir

# 0. Pre-Flight Architecture Invariant Check
Write-Host "`n[0/6] Verifying Architectural Invariants (docs/WORKFLOW_BUGS_LOG.md)..." -ForegroundColor Yellow
& "$PSScriptRoot/verify-invariants.ps1"
if ($LASTEXITCODE -ne 0) { throw "Pre-flight architectural invariant verification failed! See docs/WORKFLOW_BUGS_LOG.md." }

# 1. Build Desktop UI Frontend
Write-Host "`n[1/6] Building Desktop UI frontend with Vite..." -ForegroundColor Yellow
Set-Location "$RootDir/apps/desktop"
npm install --no-audit --prefer-offline
npm run build
if ($LASTEXITCODE -ne 0) { throw "Desktop frontend build failed" }

# 2. Build Browser Extension
Write-Host "`n[2/6] Building Browser Extension..." -ForegroundColor Yellow
Set-Location "$RootDir/extension"
npm install --no-audit --prefer-offline
npm run build
if ($LASTEXITCODE -ne 0) { throw "Browser extension build failed" }

# 3. Build Native Messaging Host (edm-nmh)
Write-Host "`n[3/6] Building edm-nmh executable..." -ForegroundColor Yellow
Set-Location $RootDir
cargo build --release -p edm-nmh
if ($LASTEXITCODE -ne 0) { throw "edm-nmh build failed" }

$nmhBuilt = "$RootDir/target/release/edm-nmh.exe"
if (-not $NoInstall -and (Test-Path $nmhBuilt)) {
    if (Test-Path "$env:LOCALAPPDATA/EDM") {
        Copy-Item -Path $nmhBuilt -Destination "$env:LOCALAPPDATA/EDM/edm-nmh.exe" -Force
        Write-Host "Provisioned updated edm-nmh.exe to $env:LOCALAPPDATA/EDM/" -ForegroundColor Green
    }
} elseif ($NoInstall) {
    Write-Host "Skipping edm-nmh.exe LocalAppData install (-NoInstall)." -ForegroundColor Yellow
}

# 4. Ensure WebView2Loader.dll is in target/release
Write-Host "`n[4/6] Verifying WebView2Loader.dll..." -ForegroundColor Yellow
$vendorWv2 = "$RootDir/assets/vendor/win-x64/WebView2Loader.dll"
$wv2Source = $null

if ((Test-Path $vendorWv2) -and (Get-Item $vendorWv2).Length -gt 1000) {
    $wv2Source = Get-Item $vendorWv2
} else {
    $wv2Source = Get-ChildItem -Path "$RootDir/target" -Recurse -Filter "WebView2Loader.dll" -ErrorAction SilentlyContinue | Where-Object { $_.FullName -notmatch "target[\\/]release[\\/]WebView2Loader\.dll" -and $_.Length -gt 1000 -and $_.FullName -match "x64" } | Select-Object -First 1
}

if (-not $wv2Source) {
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE/.cargo" }
    $wv2Source = Get-ChildItem -Path "$cargoHome/registry" -Recurse -Filter "WebView2Loader.dll" -ErrorAction SilentlyContinue | Where-Object { $_.Length -gt 1000 -and $_.FullName -match "x64" } | Select-Object -First 1
}

if ($wv2Source) {
    Copy-Item -Path $wv2Source.FullName -Destination "$RootDir/target/release/WebView2Loader.dll" -Force
    Write-Host "Copied valid WebView2Loader.dll ($($wv2Source.Length) bytes) to target/release/ from $($wv2Source.FullName)" -ForegroundColor Green
} else {
    Write-Warning "WebView2Loader.dll not found in assets/vendor, target, or cargo cache."
}

$destWv2 = "$RootDir/target/release/WebView2Loader.dll"
if ((Test-Path $destWv2) -and (Get-Item $destWv2).Length -lt 1000) {
    throw "CRITICAL BUILD ERROR: $destWv2 is corrupt or 0-bytes! Cannot build release installer."
}

# 5. Build Desktop Tauri Application & NSIS Installer
Write-Host "`n[5/6] Building Desktop Tauri App & NSIS Installer..." -ForegroundColor Yellow
Set-Location "$RootDir/apps/desktop"

# Check if MSVC is available; if so use target x86_64-pc-windows-msvc
$hasCl = Get-Command "cl.exe" -ErrorAction SilentlyContinue
if ($hasCl) {
    Write-Host "Using MSVC toolchain (x86_64-pc-windows-msvc)..." -ForegroundColor Green
    npx @tauri-apps/cli build --target x86_64-pc-windows-msvc --bundles nsis --ci
} else {
    Write-Host "MSVC not detected in path; building with active toolchain..." -ForegroundColor Yellow
    npx @tauri-apps/cli build --bundles nsis --ci
}
if ($LASTEXITCODE -ne 0) { throw "Tauri application build failed" }

# Provision updated EDM.exe and WebView2Loader.dll to LocalAppData if existing installation is present
$desktopBuilt = "$RootDir/target/release/edm-desktop-app.exe"
$wv2Built = "$RootDir/target/release/WebView2Loader.dll"
if (-not $NoInstall -and (Test-Path "$env:LOCALAPPDATA/EDM")) {
    Get-Process -Name EDM -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 300
    if (Test-Path $desktopBuilt) {
        Copy-Item -Path $desktopBuilt -Destination "$env:LOCALAPPDATA/EDM/EDM.exe" -Force
        Copy-Item -Path $desktopBuilt -Destination "$env:LOCALAPPDATA/EDM/edm-desktop-app.exe" -Force
        Write-Host "Provisioned updated EDM.exe to $env:LOCALAPPDATA/EDM/" -ForegroundColor Green
    }
    if ((Test-Path $wv2Built) -and (Get-Item $wv2Built).Length -gt 1000) {
        Copy-Item -Path $wv2Built -Destination "$env:LOCALAPPDATA/EDM/WebView2Loader.dll" -Force
        Write-Host "Provisioned updated WebView2Loader.dll to $env:LOCALAPPDATA/EDM/" -ForegroundColor Green
    }
} elseif ($NoInstall) {
    Write-Host "Skipping LocalAppData EDM install (-NoInstall)." -ForegroundColor Yellow
}

# 6. CI Safety Check: Fail if release installer or packaged assets contain localhost:1420
Write-Host "`n[6/6] Verifying Release Installer for embedded assets..." -ForegroundColor Yellow
$setupExe = Get-ChildItem -Path "$RootDir/target" -Recurse -Filter "EDM_*_x64-setup.exe" | Select-Object -First 1

if ($setupExe -and (Test-Path $setupExe.FullName)) {
    # Check that NSIS installer does not embed localhost devUrl
    $containsDevUrl = Select-String -Path $setupExe.FullName -Pattern "http://localhost:1420" -SimpleMatch -Quiet
    if ($containsDevUrl) {
        throw "CRITICAL SECURITY/BUILD FAILURE: Release installer contains 'localhost:1420' devUrl! Bundled assets were not embedded."
    } else {
        Write-Host "PASS: Release installer verified clean of devUrl ($($setupExe.Name))." -ForegroundColor Green
    }
} else {
    Write-Host "Warning: Setup installer not found in expected path." -ForegroundColor Yellow
}

Write-Host "`n==============================================" -ForegroundColor Green
Write-Host " [EDM] Release Build Complete Successfully!" -ForegroundColor Green
Write-Host "==============================================" -ForegroundColor Green
