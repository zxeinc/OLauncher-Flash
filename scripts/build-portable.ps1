# Build portable exe and zip into dist/.
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
try {
    cargo test --workspace
    cargo build --release -p okruga-ui -p okruga-cli
    New-Item -ItemType Directory -Force dist | Out-Null
    Copy-Item target/release/okruga.exe dist/ -Force
    Copy-Item pack/portable.txt dist/ -Force
    Copy-Item pack/README.txt dist/ -Force
    Remove-Item dist/OLauncher-Flash-portable.zip -ErrorAction SilentlyContinue
    Compress-Archive -Path dist/okruga.exe,dist/portable.txt,dist/README.txt -DestinationPath dist/OLauncher-Flash-portable.zip
    Write-Host "Done: dist/OLauncher-Flash-portable.zip"
} finally {
    Pop-Location
}
