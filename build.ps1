# Compila Viking Download Manager para Windows (GNU) con TDM-GCC.
$ErrorActionPreference = "Stop"

rustup target add x86_64-pc-windows-gnu

$env:PATH = "C:\Program Files (x86)\Embarcadero\Dev-Cpp\TDM-GCC-64\bin;" + $env:PATH
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = "gcc"

cargo build --release --target x86_64-pc-windows-gnu

Write-Host ""
Write-Host "Listo: target\x86_64-pc-windows-gnu\release\viking-download-manager.exe" -ForegroundColor Green
