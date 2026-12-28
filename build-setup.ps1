# Builds Vexel and its release files:
#   dist\Vexel-<version>-windows-x64.zip  (what the built-in updater downloads)
#   dist\VexelSetup-<version>.exe         (the installer, same files inside)
# Run from anywhere: powershell -ExecutionPolicy Bypass -File build-setup.ps1
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'Vexel build failed' }

# What setup installs: what the release zip holds.
$payload = Join-Path $PSScriptRoot 'target\setup-payload'
if (Test-Path $payload) { Remove-Item -Recurse -Force $payload }
New-Item -ItemType Directory $payload | Out-Null
Copy-Item 'target\release\vexel.exe', 'target\release\libmpv-2.dll', 'LICENSE', 'README.md', 'THIRD-PARTY.txt' $payload
Copy-Item 'extension' (Join-Path $payload 'extension') -Recurse
Remove-Item (Join-Path $payload 'extension\*.test.mjs') -ErrorAction SilentlyContinue

# Setup itself (built from its folder so installer\.cargo\config.toml applies:
# it links the C runtime in, so it starts on a PC without it).
$env:SETUP_PAYLOAD = $payload
Push-Location installer
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw 'Setup build failed' }
} finally {
    Pop-Location
    Remove-Item Env:SETUP_PAYLOAD
}

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
New-Item -ItemType Directory -Force dist | Out-Null

# The zip: the same files under one top folder ("Vexel-1.2.3/"), which the
# updater drops when it unpacks.
$zipRoot = Join-Path $PSScriptRoot "target\Vexel-$version"
if (Test-Path $zipRoot) { Remove-Item -Recurse -Force $zipRoot }
Copy-Item $payload $zipRoot -Recurse
$zip = "dist\Vexel-$version-windows-x64.zip"
if (Test-Path $zip) { Remove-Item $zip }
Compress-Archive -Path $zipRoot -DestinationPath $zip -CompressionLevel Optimal
Remove-Item -Recurse -Force $zipRoot
"Built $zip ($([math]::Round((Get-Item $zip).Length / 1MB, 1)) MB)"
"SHA-256: $((Get-FileHash $zip -Algorithm SHA256).Hash.ToLower())"

$out = "dist\VexelSetup-$version.exe"
Copy-Item 'installer\target\release\VexelSetup.exe' $out -Force
$hash = (Get-FileHash $out -Algorithm SHA256).Hash.ToLower()
"Built $out ($([math]::Round((Get-Item $out).Length / 1MB, 1)) MB)"
"SHA-256: $hash"
