//! Torrent y magnet (`magnet:?xt=urn:...` y archivos `.torrent`) con la librería librqbit.
//!
//! Un solo motor (sesión) compartido para todas las descargas torrent. Cada descarga corre
//! en su propio hilo y consulta el progreso cada medio segundo.
//! Reanudar: al volver a añadir el torrent, librqbit revisa lo que ya hay en disco y sigue.
//! Cancelar: borra lo descargado de ese torrent.
//!
//! Solo descarga (no hace seeding). Se compila con la característica `torrent`.

use crate::downloader::{Outcome, Shared, CONNECTING, CTRL_CANCEL, CTRL_PAUSE, DOWNLOADING};
use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, AddTorrentResponse, Session, TorrentStatsState};
use std::path::Path;
use std::sync::atomic::Ordering::{Relaxed, SeqCst};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::runtime::{Builder, Runtime};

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
    let s = rt()?
        .block_on(Session::new(dir.to_path_buf()))
        .map_err(|e| format!("No se pudo iniciar el motor torrent: {e:#}"))?;
    let _ = SESSION.set(s.clone());
    Ok(s)
}

pub fn run(shared: &Shared, url: &str, dir: &Path) -> Result<Outcome, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("No se pudo crear la carpeta: {e}"))?;
    let session = session(dir)?;
    rt()?.block_on(run_async(shared, session, url, dir))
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

    // Obtener la información del magnet puede tardar: se espera en segundo plano
    // para poder pausar o cancelar mientras tanto.
    let s2 = session.clone();
    let u2 = url.to_string();
    let adding = tokio::spawn(async move { s2.add_torrent(AddTorrent::from_url(u2), Some(opts)).await });

    let t0 = Instant::now();
    let resp = loop {
        match shared.ctrl.load(Relaxed) {
            CTRL_PAUSE => {
                adding.abort();
                return Ok(Outcome::Paused);
            }
            CTRL_CANCEL => {
                adding.abort();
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
        if t0.elapsed() > Duration::from_secs(120) {
            adding.abort();
            return Err("Torrent: no se pudo obtener la información (no hay fuentes disponibles). \
                        Reintenta más tarde."
                .to_string());
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    };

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
                return Ok(Outcome::Paused);
            }
            CTRL_CANCEL => {
                let _ = session.delete(TorrentIdOrHash::Id(id), true).await;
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

        if st.finished {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    // Terminado: se quita de la sesión (los archivos se conservan).
    let _ = session.delete(TorrentIdOrHash::Id(id), false).await;
    Ok(Outcome::Done)
}
