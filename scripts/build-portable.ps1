# Собирает портативную сборку в dist/.
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
try {
    cargo test -p okruga-core
    cargo build --release -p okruga-ui
    New-Item -ItemType Directory -Force dist | Out-Null
    Copy-Item target/release/okruga.exe dist/ -Force
    Copy-Item pack/okruga.json dist/ -Force
    Copy-Item pack/portable.txt dist/ -Force
    Copy-Item pack/README.txt dist/ -Force
    Remove-Item dist/OkrugaLauncher-portable.zip -ErrorAction SilentlyContinue
    Compress-Archive -Path dist/okruga.exe,dist/okruga.json,dist/portable.txt,dist/README.txt -DestinationPath dist/OkrugaLauncher-portable.zip
    Write-Host "Готово: dist/OkrugaLauncher-portable.zip"
} finally {
    Pop-Location
}
