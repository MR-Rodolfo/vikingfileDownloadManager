# Changelog

## Sin publicar
- Las descargas y los ajustes se guardan en disco (`%APPDATA%\VikingDownloadManager\estado.txt`). Al reabrir la app, lo que estaba a medias queda en pausa y al pulsar «Reanudar» continúa desde el archivo `.part`.
- Enlaces caducados: la descarga pasa a «Enlace caducado». Al pulsar «Reanudar» se prueba otra vez y, si sigue caducado, se abre el navegador y se espera el enlace nuevo. Al copiarlo (o pulsar «Pegar enlace») la descarga continúa donde se quedó.
- Seguridad: si el enlace nuevo es de otro archivo (otro tamaño), no se toca lo ya descargado.

## 0.1.0
- Primera versión: descargas HTTP/HTTPS, cola, pausa/reanudar/cancelar con `Range`.
- Detección de enlaces desde el portapapeles.
- Resolvedor de MediaFire.
- Ventana "Acerca de", icono generado por código y recursos de Windows.
