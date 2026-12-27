# Build portable exe and zip into dist/.
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
try {
    cargo test --workspace --locked
    if ($LASTEXITCODE -ne 0) { throw "Workspace tests failed" }
    cargo build --release --locked -p okruga-ui -p okruga-cli
    if ($LASTEXITCODE -ne 0) { throw "Release build failed" }
    New-Item -ItemType Directory -Force dist | Out-Null
    Copy-Item pack/portable.txt dist/ -Force
    Copy-Item pack/README.txt dist/ -Force
    # Always package the new binary, even if the portable copy is running.
    Compress-Archive -LiteralPath target/release/okruga.exe,pack/portable.txt,pack/README.txt -DestinationPath dist/OLauncher-Flash-portable.zip -Force
    try {
        Copy-Item -LiteralPath target/release/okruga.exe -Destination dist/okruga.exe -Force
    } catch [System.IO.IOException] {
        if (($_.Exception.HResult -band 0xffff) -notin 32,33) { throw }
        Copy-Item -LiteralPath target/release/okruga.exe -Destination dist/okruga-new.exe -Force
        Write-Warning "Portable launcher is locked. New binary saved as dist/okruga-new.exe."
    }
    Write-Host "Done: dist/OLauncher-Flash-portable.zip"
} finally {
    Pop-Location
}
