//! Torrent y magnet (`magnet:?xt=urn:...`, archivos `.torrent` del equipo y URLs de `.torrent`)
//! con la librería librqbit.
//!
//! Un solo motor (sesión) compartido para todas las descargas torrent. Cada descarga corre
//! en su propio hilo y consulta el progreso cada medio segundo.
//! Reanudar: al volver a añadir el torrent, librqbit revisa lo que ya hay en disco y sigue.
//! Cancelar: borra lo descargado de ese torrent.
//! Los magnets reciben trackers públicos extra (incluidos HTTPS, por si el UDP está bloqueado).
//!
//! Solo descarga (no hace seeding). Se compila con la característica `torrent`.

use crate::downloader::{Outcome, Shared, CONNECTING, CTRL_CANCEL, CTRL_PAUSE, DOWNLOADING};
use crate::util::percent_decode;
use librqbit::api::TorrentIdOrHash;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, Session, SessionOptions, TorrentStatsState,
};
use std::path::Path;
use std::sync::atomic::Ordering::{Relaxed, SeqCst};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::runtime::{Builder, Runtime};

/// Trackers públicos que se añaden al magnet si todavía no los trae: (clave para detectarlo, valor codificado).
const EXTRA_TRACKERS: &[(&str, &str)] = &[
    ("tracker.tamersunion.org", "https%3A%2F%2Ftracker.tamersunion.org%3A443%2Fannounce"),
    ("tracker.gbitt.info", "https%3A%2F%2Ftracker.gbitt.info%3A443%2Fannounce"),
    ("tracker.opentrackr.org", "udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce"),
    ("open.stealth.si", "udp%3A%2F%2Fopen.stealth.si%3A80%2Fannounce"),
    ("tracker.torrent.eu.org", "udp%3A%2F%2Ftracker.torrent.eu.org%3A451%2Fannounce"),
    ("exodus.desync.com", "udp%3A%2F%2Fexodus.desync.com%3A6969%2Fannounce"),
    ("open.demonii.com", "udp%3A%2F%2Fopen.demonii.com%3A1337%2Fannounce"),
];

fn with_trackers(magnet: &str) -> String {
    let lower = magnet.to_ascii_lowercase();
    let mut out = magnet.to_string();
    for (host, enc) in EXTRA_TRACKERS {
        if !lower.contains(host) {
            out.push_str("&tr=");
            out.push_str(enc);
        }
    }
    out
}

fn rt() -> Result<&'static Runtime, String> {
    static RT: OnceLock<Runtime> = OnceLock::new();
    if let Some(r) = RT.get() {
        return Ok(r);
    }
    let r = Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| format!("No se pudo iniciar el motor torrent: {e}"))?;
    let _ = RT.set(r);
    RT.get().ok_or_else(|| "No se pudo iniciar el motor torrent.".to_string())
}

/// Sesión compartida (se crea la primera vez que se necesita).
///
/// Por defecto la librería guarda un puerto UDP fijo para el DHT en un archivo global del PC;
/// si otra copia de la app u otro programa de torrents ya lo usa, falla con el error 10048
/// («Solo se permite un uso de cada dirección de socket»). Por eso se usa un puerto aleatorio
/// y sin guardar. Si aun así falla, se reintenta sin DHT (solo trackers).
fn session(dir: &Path) -> Result<Arc<Session>, String> {
    static SESSION: OnceLock<Arc<Session>> = OnceLock::new();
    static INIT: Mutex<()> = Mutex::new(());
    if let Some(s) = SESSION.get() {
        return Ok(s.clone());
    }
    let _guard = INIT.lock().unwrap();
    if let Some(s) = SESSION.get() {
        return Ok(s.clone());
    }

    let rt = rt()?;

    let mut opts = SessionOptions::default();
    if let Some(d) = opts.dht.as_mut() {
        d.persistence = None;
        d.port = None;
    }
    let s = match rt.block_on(Session::new_with_opts(dir.to_path_buf(), opts)) {
        Ok(s) => s,
        Err(e1) => {
            let mut opts = SessionOptions::default();
            opts.dht = None;
            rt.block_on(Session::new_with_opts(dir.to_path_buf(), opts))
                .map_err(|e2| {
                    format!("No se pudo iniciar el motor torrent: {e1:#} | sin DHT: {e2:#}")
                })?
        }
    };
    let _ = SESSION.set(s.clone());
    Ok(s)
}

pub fn run(shared: &Shared, url: &str, dir: &Path) -> Result<Outcome, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("No se pudo crear la carpeta: {e}"))?;
    let session = session(dir)?;
    rt()?.block_on(run_async(shared, session, url, dir))
}

fn set_status(shared: &Shared, text: Option<String>) {
    shared.info.lock().unwrap().error = text;
}

async fn run_async(
    shared: &Shared,
    session: Arc<Session>,
    url: &str,
    dir: &Path,
) -> Result<Outcome, String> {
    let opts = AddTorrentOptions {
        // Permite continuar sobre archivos que ya existen (reanudar).
        overwrite: true,
        output_folder: Some(dir.to_string_lossy().to_string()),
        ..Default::default()
    };

    // Origen: archivo .torrent del equipo, magnet (con trackers extra) o URL de un .torrent.
    let lower = url.to_ascii_lowercase();
    let source = if lower.starts_with("file:///") {
        let path = percent_decode(&url[8..]);
        let bytes = std::fs::read(&path)
            .map_err(|e| format!("No se pudo leer el archivo .torrent ({path}): {e}"))?;
        AddTorrent::from_bytes(bytes)
    } else if lower.starts_with("magnet:") {
        AddTorrent::from_url(with_trackers(url))
    } else {
        AddTorrent::from_url(url.to_string())
    };

    // Obtener la información del magnet puede tardar: se espera en segundo plano
    // para poder pausar o cancelar mientras tanto.
    let s2 = session.clone();
    let adding = tokio::spawn(async move { s2.add_torrent(source, Some(opts)).await });

    let t0 = Instant::now();
    let resp = loop {
        match shared.ctrl.load(Relaxed) {
            CTRL_PAUSE => {
                adding.abort();
                set_status(shared, None);
                return Ok(Outcome::Paused);
            }
            CTRL_CANCEL => {
                adding.abort();
                set_status(shared, None);
                return Ok(Outcome::Canceled);
            }
            _ => {}
        }
        if adding.is_finished() {
            break adding
                .await
                .map_err(|e| format!("Error interno del motor torrent: {e}"))?
                .map_err(|e| format!("Torrent: {e:#}"))?;
        }
        if t0.elapsed() > Duration::from_secs(300) {
            adding.abort();
            return Err("Torrent: no se pudo obtener la información en 5 minutos (no se encontraron \
                        fuentes). Puede que tu red o el firewall bloqueen los torrents (permite la app en \
                        el Firewall de Windows) o que el enlace tenga pocas fuentes. Reintenta más tarde."
                .to_string());
        }
        set_status(
            shared,
            Some(format!(
                "Buscando información del torrent... {} s (puede tardar si hay pocas fuentes)",
                t0.elapsed().as_secs()
            )),
        );
        tokio::time::sleep(Duration::from_millis(300)).await;
    };
    set_status(shared, None);

    let (id, handle) = match resp {
        AddTorrentResponse::Added(id, h) | AddTorrentResponse::AlreadyManaged(id, h) => (id, h),
        _ => return Err("Torrent: no se pudo añadir el torrent.".to_string()),
    };
    // Si estaba en pausa dentro de la sesión, lo reactiva (si ya corre, se ignora el aviso).
    let _ = session.unpause(&handle).await;

    let mut named = false;
    loop {
        match shared.ctrl.load(Relaxed) {
            CTRL_PAUSE => {
                let _ = session.pause(&handle).await;
                set_status(shared, None);
                return Ok(Outcome::Paused);
            }
            CTRL_CANCEL => {
                let _ = session.delete(TorrentIdOrHash::Id(id), true).await;
                set_status(shared, None);
                return Ok(Outcome::Canceled);
            }
            _ => {}
        }

        if !named {
            if let Some(n) = handle.name() {
                let mut i = shared.info.lock().unwrap();
                i.filename = Some(n.clone());
                i.final_path = Some(dir.join(&n));
                named = true;
            }
        }

        let st = handle.stats();
        if let Some(e) = &st.error {
            return Err(format!("Torrent: {e}"));
        }
        shared.total.store(st.total_bytes, Relaxed);
        shared.downloaded.store(st.progress_bytes, Relaxed);
        let speed = st
            .live
            .as_ref()
            .map(|l| (l.download_speed.mbps * 1024.0 * 1024.0) as u64)
            .unwrap_or(0);
        shared.speed.store(speed, Relaxed);
        let live = matches!(st.state, TorrentStatsState::Live);
        shared.state.store(if live { DOWNLOADING } else { CONNECTING }, SeqCst);
        set_status(
            shared,
            if live {
                None
            } else {
                Some("Preparando el torrent: comprobando archivos y buscando fuentes...".to_string())
            },
        );

        if st.finished {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    set_status(shared, None);
    // Terminado: se quita de la sesión (los archivos se conservan).
    let _ = session.delete(TorrentIdOrHash::Id(id), false).await;
    Ok(Outcome::Done)
}
