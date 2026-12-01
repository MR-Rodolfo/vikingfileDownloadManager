# Changelog

## Sin publicar
- **Torrent / magnet:** acepta enlaces `magnet:?xt=urn:...` y enlaces a archivos `.torrent` (motor librqbit). Reanuda lo ya descargado al reabrir. Solo descarga (no hace seeding). Se puede compilar sin esto con `--no-default-features`.
- **Mega (mega.nz):** descarga archivos con su clave (`/file/ID#CLAVE` y el formato viejo `#!ID!CLAVE`): consulta la API de Mega, obtiene el enlace temporal y descifra mientras descarga. Reanuda descifrando desde la posición del `.part`. Si el enlace temporal caduca, se pide otro solo. Carpetas de Mega: aún no.
- **Enlaces sin `https://`:** `mega.nz/...`, `www.sitio.com/archivo.zip`, etc. se reconocen solos (al copiar, solo sitios conocidos; al pegar a mano, cualquier `dominio.com/ruta`).
- **Prioridad en la cola:** Torrent y Mega arrancan antes que el resto.
- Error 509 (límite de transferencia agotado) se muestra con un mensaje claro, sin confundirlo con un enlace caducado.
- Las descargas y los ajustes se guardan en disco (`%APPDATA%\VikingDownloadManager\estado.txt`). Al reabrir la app, lo que estaba a medias queda en pausa y al pulsar «Reanudar» continúa desde el archivo `.part`.
- Enlaces caducados: la descarga pasa a «Enlace caducado». Al pulsar «Reanudar» se prueba otra vez y, si sigue caducado, se abre el navegador y se espera el enlace nuevo. Al copiarlo (o pulsar «Pegar enlace») la descarga continúa donde se quedó.
- Seguridad: si el enlace nuevo es de otro archivo (otro tamaño), no se toca lo ya descargado.

## 0.1.0
- Primera versión: descargas HTTP/HTTPS, cola, pausa/reanudar/cancelar con `Range`.
- Detección de enlaces desde el portapapeles.
- Resolvedor de MediaFire.
- Ventana "Acerca de", icono generado por código y recursos de Windows.
