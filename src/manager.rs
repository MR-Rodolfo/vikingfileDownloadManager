//! Gestor de descargas: cola, control y monitor del portapapeles.
//! Corre en hilos propios, así funciona aunque la ventana esté minimizada.

use crate::downloader::*;
use crate::util::default_download_dir;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Task {
    pub id: u64,
    pub url: String,
    pub dir: PathBuf,
    pub shared: Arc<Shared>,
}

/// Copia de solo lectura de una tarea para dibujarla en la interfaz.
pub struct Snap {
    pub id: u64,
    pub url: String,
    pub filename: Option<String>,
    pub path: Option<PathBuf>,
    pub dir: PathBuf,
    pub state: u8,
    pub downloaded: u64,
    pub total: u64,
    pub speed: u64,
    pub error: Option<String>,
}

pub struct Core {
    pub tasks: Mutex<Vec<Task>>,
    pub max_parallel: AtomicUsize,
    pub auto_clip: AtomicBool,
    pub dir: Mutex<PathBuf>,
    next_id: AtomicU64,
    notice: Mutex<Option<(String, Instant)>>,
}

fn is_live(state: u8) -> bool {
    matches!(state, QUEUED | CONNECTING | DOWNLOADING | PAUSED)
}

impl Core {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            tasks: Mutex::new(Vec::new()),
            max_parallel: AtomicUsize::new(3),
            auto_clip: AtomicBool::new(true),
            dir: Mutex::new(default_download_dir()),
            next_id: AtomicU64::new(1),
            notice: Mutex::new(None),
        })
    }

    pub fn notify(&self, msg: impl Into<String>) {
        *self.notice.lock().unwrap() = Some((msg.into(), Instant::now()));
    }

    pub fn current_notice(&self) -> Option<String> {
        self.notice
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(_, t)| t.elapsed() < Duration::from_secs(6))
            .map(|(m, _)| m.clone())
    }

    /// Añade todos los enlaces http(s) encontrados en `text`. Devuelve cuántos.
    pub fn add_urls(&self, text: &str) -> usize {
        let dir = self.dir.lock().unwrap().clone();
        let mut added = 0;
        let mut dups = 0;
        let mut torrent = false;
        {
            let mut tasks = self.tasks.lock().unwrap();
            for raw in text.split_whitespace() {
                let tok = raw.trim_matches(|c: char| {
                    matches!(c, '"' | '\'' | '<' | '>' | '(' | ')' | ',' | ';')
                });
                let lower = tok.to_ascii_lowercase();
                let base = lower.split(|c: char| c == '?' || c == '#').next().unwrap_or("");
                if lower.starts_with("magnet:") || (lower.starts_with("http") && base.ends_with(".torrent")) {
                    torrent = true;
                    continue;
                }
                if !(lower.starts_with("http://") || lower.starts_with("https://")) || tok.len() < 10 {
                    continue;
                }
                if tasks.iter().any(|t| t.url == tok && is_live(t.shared.state.load(SeqCst))) {
                    dups += 1;
                    continue;
                }
                let id = self.next_id.fetch_add(1, SeqCst);
                tasks.push(Task {
                    id,
                    url: tok.to_string(),
                    dir: dir.clone(),
                    shared: Shared::new(),
                });
                added += 1;
            }
        }
        if added > 0 {
            self.notify(format!("Añadidos {added} enlace(s) a la cola"));
        } else if torrent {
            self.notify("Torrent/magnet aún no está soportado en esta versión");
        } else if dups > 0 {
            self.notify("Ese enlace ya está en la lista");
        }
        added
    }

    pub fn snapshot(&self) -> Vec<Snap> {
        self.tasks
            .lock()
            .unwrap()
            .iter()
            .map(|t| {
                let s = &t.shared;
                let info = s.info.lock().unwrap();
                Snap {
                    id: t.id,
                    url: t.url.clone(),
                    filename: info.filename.clone(),
                    path: info.final_path.clone(),
                    dir: t.dir.clone(),
                    state: s.state.load(SeqCst),
                    downloaded: s.downloaded.load(Relaxed),
                    total: s.total.load(Relaxed),
                    speed: s.speed.load(Relaxed),
                    error: info.error.clone(),
                }
            })
            .collect()
    }

    /// Arranca tareas en cola respetando el máximo de descargas simultáneas.
    pub fn tick(&self) {
        let max = self.max_parallel.load(Relaxed).max(1);
        let tasks = self.tasks.lock().unwrap();
        let active = tasks
            .iter()
            .filter(|t| matches!(t.shared.state.load(SeqCst), CONNECTING | DOWNLOADING))
            .count();
        let mut free = max.saturating_sub(active);
        for t in tasks.iter() {
            if free == 0 {
                break;
            }
            if t.shared.state.load(SeqCst) == QUEUED {
                t.shared.ctrl.store(CTRL_RUN, SeqCst);
                t.shared.state.store(CONNECTING, SeqCst);
                spawn(t.shared.clone(), t.url.clone(), t.dir.clone());
                free -= 1;
            }
        }
    }

    pub fn pause(&self, id: u64) {
        for t in self.tasks.lock().unwrap().iter().filter(|t| t.id == id) {
            match t.shared.state.load(SeqCst) {
                QUEUED => t.shared.state.store(PAUSED, SeqCst),
                CONNECTING | DOWNLOADING => t.shared.ctrl.store(CTRL_PAUSE, SeqCst),
                _ => {}
            }
        }
    }

    pub fn resume(&self, id: u64) {
        for t in self.tasks.lock().unwrap().iter().filter(|t| t.id == id) {
            if matches!(t.shared.state.load(SeqCst), PAUSED | ERROR | CANCELED) {
                t.shared.info.lock().unwrap().error = None;
                t.shared.ctrl.store(CTRL_RUN, SeqCst);
                t.shared.state.store(QUEUED, SeqCst);
            }
        }
    }

    pub fn cancel(&self, id: u64) {
        for t in self.tasks.lock().unwrap().iter().filter(|t| t.id == id) {
            match t.shared.state.load(SeqCst) {
                QUEUED | PAUSED => {
                    let name = t.shared.info.lock().unwrap().filename.clone();
                    remove_part(&t.dir, &name);
                    t.shared.state.store(CANCELED, SeqCst);
                }
                CONNECTING | DOWNLOADING => t.shared.ctrl.store(CTRL_CANCEL, SeqCst),
                _ => {}
            }
        }
    }

    /// Quita de la lista (si no está completada, borra también el .part).
    pub fn remove(&self, id: u64) {
        let mut tasks = self.tasks.lock().unwrap();
        if let Some(t) = tasks.iter().find(|t| t.id == id) {
            match t.shared.state.load(SeqCst) {
                DONE => {}
                CONNECTING | DOWNLOADING => t.shared.ctrl.store(CTRL_CANCEL, SeqCst),
                _ => {
                    let name = t.shared.info.lock().unwrap().filename.clone();
                    remove_part(&t.dir, &name);
                }
            }
        }
        tasks.retain(|t| t.id != id);
    }

    pub fn clear_finished(&self) {
        self.tasks
            .lock()
            .unwrap()
            .retain(|t| !matches!(t.shared.state.load(SeqCst), DONE | CANCELED));
    }

    pub fn pause_all(&self) {
        let ids: Vec<u64> = self.tasks.lock().unwrap().iter().map(|t| t.id).collect();
        ids.into_iter().for_each(|id| self.pause(id));
    }

    pub fn resume_all(&self) {
        let ids: Vec<u64> = self.tasks.lock().unwrap().iter().map(|t| t.id).collect();
        ids.into_iter().for_each(|id| self.resume(id));
    }
}

/// Inicia los hilos de fondo: planificador de cola y monitor del portapapeles.
pub fn start_background(core: Arc<Core>) {
    let c = core.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(300));
        c.tick();
    });

    std::thread::spawn(move || {
        let mut clip = match arboard::Clipboard::new() {
            Ok(c) => c,
            Err(_) => return,
        };
        // El contenido que ya estaba copiado al abrir la app se ignora.
        let mut last = clip.get_text().unwrap_or_default();
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let Ok(text) = clip.get_text() else { continue };
            if text == last {
                continue;
            }
            last = text.clone();
            if core.auto_clip.load(Relaxed) && text.len() < 20_000 {
                core.add_urls(&text);
            }
        }
    });
}
