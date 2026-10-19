# Build Game Projector (release) and put the exe in .\dist
# Needs Rust with the MSVC toolchain: https://rustup.rs (choose the default MSVC option).
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "Rust nerastas. Įdiek iš https://rustup.rs ir paleisk iš naujo." -ForegroundColor Yellow
    exit 1
}

cargo build --release
New-Item -ItemType Directory -Force -Path dist | Out-Null
Copy-Item target\release\game-projector.exe dist\ -Force
Write-Host "Paruošta: dist\game-projector.exe" -ForegroundColor Green
