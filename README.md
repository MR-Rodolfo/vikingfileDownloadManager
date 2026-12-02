# Viking Download Manager

Gestor de descargas de escritorio para Windows, escrito en **Rust**: ligero, rápido y con interfaz moderna (egui).

<a [href="https://github.com/MR-Rodolfo/vikingfileDownloadManager/releases#release-vikingfileDownloadManager3.0">Releases</a>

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

## Compilar (Windows)

Guía completa con solución de problemas: [`compilador/COMO_COMPILAR.txt`](compilador/COMO_COMPILAR.txt).

**Requisitos (una sola vez):**
1. [Rust](https://rustup.rs) (opción 1 por defecto).
2. [MSYS2](https://www.msys2.org). Luego, en la terminal *MSYS2 MINGW64*: `pacman -S mingw-w64-x86_64-gcc`.

> No uses el GCC viejo de Dev-C++/TDM-GCC: falla con Rust (`cannot find -lgcc_eh`, `dlltool`).

**Compilar:** en PowerShell, dentro de la carpeta del proyecto:

```powershell
powershell -ExecutionPolicy Bypass -File .\compilador\compilar.ps1
```

El ejecutable queda en:

```
target\x86_64-pc-windows-gnu\release\viking-download-manager.exe
```

El icono se incrusta en el `.exe` automáticamente.

## Estructura

```
src/main.rs        Punto de entrada y ventana
src/app.rs         Interfaz (egui)
src/manager.rs     Cola, control de tareas y monitor del portapapeles
src/downloader.rs  Motor de descarga (Range, pausa, cancelar, MediaFire)
src/util.rs        Utilidades
src/iconart.rs     Icono dibujado por código
build.rs           Genera e incrusta el .ico y datos de versión
compilador/        Script y guía paso a paso para compilar
```

## Notas

- Si cierras la app, las descargas en curso se detienen; los `.part` se conservan.
- La lista de descargas no se guarda entre sesiones (por ahora).
- Usa esta herramienta solo con contenido que tengas derecho a descargar.

## Autores

**xyvenqorix** (creador)
- GitHub: [MR-Rodolfo](https://github.com/MR-Rodolfo)
- Web: <https://xyvenqorix.vercel.app>
- Teléfono: 56639178

**Claude** (Anthropic): colaborador en el desarrollo. Ver [CONTRIBUTORS.md](CONTRIBUTORS.md).

## Licencia

[MIT](LICENSE)  
