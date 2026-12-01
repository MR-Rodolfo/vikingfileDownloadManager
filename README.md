# Viking Download Manager

Gestor de descargas de escritorio para Windows, escrito en **Rust**: ligero, rápido y con interfaz moderna (egui).

## Características

- Descargas HTTP/HTTPS con **barra de progreso**, velocidad y tiempo restante.
- **Detecta enlaces al copiar (Ctrl+C)** mientras la app está abierta y los agrega solos.
- También puedes **pegar uno o varios enlaces** (uno por línea).
- **Pausar, reanudar y cancelar**. La reanudación usa `Range`, así que continúa donde se quedó (incluso tras reiniciar la app, si el `.part` sigue en la carpeta).
- **Cola** con número de descargas simultáneas configurable (1-8).
- Resolución automática de enlaces de **MediaFire**.
- Carpeta de destino configurable, botones *Abrir* / *Abrir carpeta*.
- Ventana **Acerca de** con información del creador.
- Icono propio generado por código (no hay archivos binarios en el repo).

## Estado de soporte

| Fuente | Estado |
|---|---|
| Enlaces directos http/https | Soportado |
| MediaFire (`/file/...`) | Soportado (si MediaFire no pide captcha) |
| Torrent / magnet | **No soportado todavía** (la app avisa) |
| Google Drive, Mega, etc. | Pendiente |

Para añadir otro sitio, agrega un resolvedor en `resolve()` de `src/downloader.rs`.

## Compilar (Windows, toolchain GNU + TDM-GCC)

Opción rápida: ejecuta `build.ps1` en PowerShell. O manualmente:

```powershell
rustup target add x86_64-pc-windows-gnu

$env:PATH = "C:\Program Files (x86)\Embarcadero\Dev-Cpp\TDM-GCC-64\bin;" + $env:PATH
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = "gcc"

cargo build --release --target x86_64-pc-windows-gnu
```

El ejecutable queda en:

```
target\x86_64-pc-windows-gnu\release\viking-download-manager.exe
```

Requisitos: Rust (`rustup`) y un GCC para Windows con `windres` (TDM-GCC lo incluye). El icono se incrusta en el `.exe` automáticamente.

## Estructura

```
src/main.rs        Punto de entrada y ventana
src/app.rs         Interfaz (egui)
src/manager.rs     Cola, control de tareas y monitor del portapapeles
src/downloader.rs  Motor de descarga (Range, pausa, cancelar, MediaFire)
src/util.rs        Utilidades
src/iconart.rs     Icono dibujado por código
build.rs           Genera e incrusta el .ico y datos de versión
```

## Notas

- Si cierras la app, las descargas en curso se detienen; los `.part` se conservan.
- La lista de descargas no se guarda entre sesiones (por ahora).
- Usa esta herramienta solo con contenido que tengas derecho a descargar.

## Autor

**xyvenqorix**
- GitHub: [MR-Rodolfo](https://github.com/MR-Rodolfo)
- Web: <https://xyvenqorix.vercel.app>
- Teléfono: 56639178

Colaboración en el desarrollo: Claude (Anthropic).

## Licencia

[MIT](LICENSE)
