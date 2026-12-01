# Compila Viking Download Manager (Windows GNU) con MSYS2 MinGW.
# Uso (desde la raiz del proyecto, donde esta Cargo.toml):
#   powershell -ExecutionPolicy Bypass -File .\compilador\compilar.ps1
#
# Primero compila con soporte torrent. Si eso falla, reintenta SIN torrent
# (HTTP, MediaFire y Mega siguen funcionando).

# Ir a la raiz del proyecto (carpeta padre de /compilador)
Set-Location (Split-Path $PSScriptRoot -Parent)

# Rust y el compilador GCC nuevo (MSYS2). Si tu MSYS2 esta en otra ruta, cambiala aqui.
$env:PATH = "$env:USERPROFILE\.cargo\bin;C:\msys64\mingw64\bin;" + $env:PATH
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = "gcc"

Write-Host "--- Versiones ---" -ForegroundColor Cyan
gcc --version | Select-Object -First 1
cargo --version

rustup target add x86_64-pc-windows-gnu

Write-Host "--- Compilando con torrent (la primera vez tarda bastante) ---" -ForegroundColor Cyan
cargo build --release --target x86_64-pc-windows-gnu

$sinTorrent = $false
if ($LASTEXITCODE -ne 0) {
    Write-Host ""
    Write-Host "Fallo con soporte torrent. Reintentando SIN torrent (HTTP, MediaFire y Mega siguen funcionando)..." -ForegroundColor Yellow
    cargo build --release --target x86_64-pc-windows-gnu --no-default-features
    $sinTorrent = $true
}

if ($LASTEXITCODE -ne 0) {
    Write-Host ""
    Write-Host "ERROR: no compilo. Copia el texto de arriba (desde el primer 'error')." -ForegroundColor Red
    exit 1
}

$exe = Join-Path (Get-Location) "target\x86_64-pc-windows-gnu\release\viking-download-manager.exe"
Write-Host ""
if ($sinTorrent) {
    Write-Host "LISTO (sin torrent): $exe" -ForegroundColor Yellow
    Write-Host "Para ayudar a arreglar el torrent, copia el primer error de la compilacion con torrent y reportalo." -ForegroundColor Yellow
} else {
    Write-Host "LISTO: $exe" -ForegroundColor Green
}
explorer.exe (Split-Path $exe)
