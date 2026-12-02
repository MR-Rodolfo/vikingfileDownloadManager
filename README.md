# Viking Download Manager

Gestor de descargas de escritorio para Windows, escrito en **Rust**: ligero, rápido y con interfaz moderna (egui).

<a href="https://github.com/MR-Rodolfo/vikingfileDownloadManager/releases/tag/vikingfileDownloadManagerv1.2">Releases</a>

## Características

- Descargas con **barra de progreso**, velocidad y tiempo restante.
- **Torrent / magnet** (`magnet:?xt=urn:...` y archivos `.torrent`). El botón **Abrir .torrent** permite elegir un archivo `.torrent` de tu PC.
- **Mega** (`mega.nz`), con descifrado automático.
- **Google Drive, Dropbox, GitHub y Pixeldrain** (archivos públicos): el enlace de la página se convierte solo en enlace directo.
- **MediaFire** y cualquier **enlace directo http/https**.
- Reconoce enlaces **sin escribir `https://`** (`mega.nz/file/...`, `www.sitio.com/archivo.zip`).
- **Detecta enlaces al copiar (Ctrl+C)** mientras la app está abierta y los agrega solos.
- También puedes **pegar uno o varios enlaces** (uno por línea).
- **Pausar, reanudar y cancelar**. La reanudación usa `Range`, así que continúa donde se quedó.
- **Se guarda todo**: al cerrar y reabrir, las descargas siguen en la lista y continúan donde se quedaron.
- **Enlace caducado**: la app abre el navegador y sigue con el enlace nuevo, sin perder lo descargado.
- **Cola** con número de descargas simultáneas configurable (1-8). Torrent y Mega van primero.
- Carpeta de destino configurable, botones *Abrir* / *Abrir carpeta*.
- Ventana **Acerca de** con información del creador.
- Icono propio generado por código (no hay archivos binarios en el repo).

## Estado de soporte

| Fuente | Estado |
|---|---|
| Enlaces directos http/https | Soportado |
| MediaFire (`/file/...`) | Soportado (si MediaFire no pide captcha) |
| Mega (archivos) | Soportado. Carpetas de Mega: pendiente |
| Torrent / magnet | Soportado (solo descarga, sin seeding) |
| Archivo `.torrent` del equipo | Soportado (botón *Abrir .torrent*) |
| Google Drive (archivos públicos) | Soportado. No funciona con archivos privados ni con los que piden iniciar sesión |
| Dropbox (enlaces compartidos) | Soportado |
| GitHub (`blob`, `raw`, releases) | Soportado |
| Pixeldrain | Soportado |
| Carpetas de Drive/Dropbox, y sitios que piden captcha, espera o inicio de sesión | No soportado |

> Mega, torrent y los enlaces de Drive/Dropbox/GitHub/Pixeldrain **aún están poco probados**. Si algo falla, abre un Issue con el mensaje de error.
> Mega limita la transferencia por IP: si se agota, la app lo avisa y puedes reintentar más tarde.
> La app no salta captchas ni inicios de sesión: solo descarga archivos que cualquiera puede bajar.

Para añadir otro sitio, agrega la conversión a enlace directo en `direct_link()` de `src/links.rs` (o un resolvedor en `resolve()` de `src/downloader.rs` si hace falta leer la página).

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

La primera vez tarda bastante (el torrent trae muchas librerías). Si la compilación con torrent falla, el script reintenta solo **sin torrent** (HTTP, MediaFire y Mega siguen funcionando). Para compilar sin torrent a mano: `cargo build --release --target x86_64-pc-windows-gnu --no-default-features`.

El ejecutable queda en:

```
target\x86_64-pc-windows-gnu\release\viking-download-manager.exe
```

El icono se incrusta en el `.exe` automáticamente.

## Estructura

```
src/main.rs        Punto de entrada y ventana
src/app.rs         Interfaz (egui)
src/manager.rs     Cola, control de tareas, guardado y monitor del portapapeles
src/downloader.rs  Motor de descarga (Range, pausa, cancelar, MediaFire)
src/mega.rs        Mega: API, clave y descifrado
src/torrent.rs     Torrent/magnet (librqbit, opcional)
src/links.rs       Reconocimiento de enlaces (http, magnet, Mega, sin https) y conversión a enlace directo (Drive, Dropbox, GitHub, Pixeldrain)
src/persist.rs     Guardado del estado en disco
src/util.rs        Utilidades
src/iconart.rs     Icono dibujado por código
build.rs           Genera e incrusta el .ico y datos de versión
compilador/        Script y guía paso a paso para compilar
```

## Notas

- La lista de descargas y los ajustes se guardan en `%APPDATA%\VikingDownloadManager\`.
- Usa esta herramienta solo con contenido que tengas derecho a descargar.

## Autores

**xyvenqorix** (creador)
- GitHub: [MR-Rodolfo](https://github.com/MR-Rodolfo)
- Web: <https://xyvenqorix.vercel.app>
- Teléfono: 56639178

**Claude** (Anthropic): colaborador en el desarrollo. Ver [CONTRIBUTORS.md](CONTRIBUTORS.md).

## Licencia

[MIT](LICENSE)
