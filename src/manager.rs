//! Gestor de descargas: cola, control, monitor del portapapeles y guardado del estado.
//! Corre en hilos propios, así funciona aunque la ventana esté minimizada.

use crate::downloader::*;
use crate::links;
use crate::persist;
use crate::util::{default_download_dir, open_url, shorten};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Task {
    pub id: u64,
    pub url: String,
    /// Primer enlace que se pegó (se abre en el navegador para pedir uno nuevo).
    pub origin: String,
    pub dir: PathBuf,
    pub shared: Arc<Shared>,
}

/// Copia de solo lectura de una tarea para dibujarla en la interfaz.
pub struct Snap {
    pub id: u64,
    pub url: String,
    pub origin: String,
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
    last_saved: Mutex<String>,
}

fn is_live(state: u8) -> bool {
    matches!(state, QUEUED | CONNECTING | DOWNLOADING | PAUSED | EXPIRED | WAITING)
}

impl Core {
    pub fn new() -> Arc<Self> {
        let core = Arc::new(Self {
            tasks: Mutex::new(Vec::new()),
            max_parallel: AtomicUsize::new(3),
            auto_clip: AtomicBool::new(true),
            dir: Mutex::new(default_download_dir()),
            next_id: AtomicU64::new(1),
            notice: Mutex::new(None),
            last_saved: Mutex::new(String::new()),
        });
        core.load_state();
        core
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

    /// Añade los enlaces encontrados en `text` (pegados a mano). Devuelve cuántos.
    /// Reconoce http(s), magnet:?xt=urn:..., Mega y enlaces escritos sin `https://`.
    pub fn add_urls(&self, text: &str) -> usize {
        self.add_inner(text, false)
    }

    /// Igual, pero para lo que se copia (Ctrl+C): solo acepta sitios conocidos sin `https://`.
    pub fn add_clipboard(&self, text: &str) -> usize {
        self.add_inner(text, true)
    }

    /// Si hay una descarga esperando un enlace nuevo, el primer enlace del mismo tipo se lo da a ella.
    fn add_inner(&self, text: &str, from_clipboard: bool) -> usize {
        let dir = self.dir.lock().unwrap().clone();
        let mut added = 0;
        let mut applied = 0;
        let mut dups = 0;
        {
            let mut tasks = self.tasks.lock().unwrap();
            for raw in text.split_whitespace() {
                let trimmed = raw.trim_matches(|c: char| {
                    matches!(c, '"' | '\'' | '<' | '>' | '(' | ')' | ',' | ';')
                });
                let Some(tok) = links::normalize_link(trimmed, from_clipboard) else { continue };

                // ¿Hay una descarga esperando un enlace nuevo? Se lo damos a ella y sigue donde se quedó.
                if let Some(i) = tasks.iter().position(|t| {
                    t.shared.state.load(SeqCst) == WAITING
                        && t.url != tok
                        && links::kind(&t.url) == links::kind(&tok)
                }) {
                    let t = &mut tasks[i];
                    t.url = tok.clone();
                    t.shared.info.lock().unwrap().error = None;
                    t.shared.ctrl.store(CTRL_RUN, SeqCst);
                    t.shared.retried.store(true, SeqCst);
                    t.shared.browser_opened.store(false, SeqCst);
                    t.shared.state.store(QUEUED, SeqCst);
                    applied += 1;
                    continue;
                }
                if tasks.iter().any(|t| t.url == tok && is_live(t.shared.state.load(SeqCst))) {
                    dups += 1;
                    continue;
                }
                let id = self.next_id.fetch_add(1, SeqCst);
                tasks.push(Task {
                    id,
                    url: tok.clone(),
                    origin: tok,
                    dir: dir.clone(),
                    shared: Shared::new(),
                });
                added += 1;
            }
        }
        if applied > 0 {
            self.notify("Enlace nuevo recibido: la descarga continúa donde se quedó");
        } else if added > 0 {
            self.notify(format!("Añadidos {added} enlace(s) a la cola"));
        } else if dups > 0 {
            self.notify("Ese enlace ya está en la lista");
        }
        added + applied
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
                    origin: t.origin.clone(),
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
    /// Torrent y Mega tienen prioridad sobre el resto.
    pub fn tick(&self) {
        let max = self.max_parallel.load(Relaxed).max(1);
        let tasks = self.tasks.lock().unwrap();

        // Si una descarga necesita un enlace nuevo, se abre el navegador (de una en una).
        if let Some(t) = tasks.iter().find(|t| t.shared.state.load(SeqCst) == WAITING) {
            if !t.shared.browser_opened.swap(true, SeqCst) {
                open_url(&t.origin);
                let name = t
                    .shared
                    .info
                    .lock()
                    .unwrap()
                    .filename
                    .clone()
                    .unwrap_or_else(|| shorten(&t.url, 40));
                self.notify(format!(
                    "«{}» necesita un enlace nuevo: se abrió el navegador. Copia el enlace nuevo y seguirá donde se quedó",
                    shorten(&name, 40)
                ));
            }
        }

        let active = tasks
            .iter()
            .filter(|t| matches!(t.shared.state.load(SeqCst), CONNECTING | DOWNLOADING))
            .count();
        let mut free = max.saturating_sub(active);

        // Orden de arranque: primero torrent/Mega, después el resto (cada grupo en su orden).
        let mut order: Vec<&Task> = tasks.iter().collect();
        order.sort_by_key(|t| if links::is_priority(&t.url) { 0u8 } else { 1u8 });
        for t in order {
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
                QUEUED | EXPIRED | WAITING => t.shared.state.store(PAUSED, SeqCst),
                CONNECTING | DOWNLOADING => t.shared.ctrl.store(CTRL_PAUSE, SeqCst),
                _ => {}
            }
        }
    }

    pub fn resume(&self, id: u64) {
        for t in self.tasks.lock().unwrap().iter().filter(|t| t.id == id) {
            if matches!(t.shared.state.load(SeqCst), PAUSED | ERROR | CANCELED | EXPIRED) {
                t.shared.info.lock().unwrap().error = None;
                t.shared.ctrl.store(CTRL_RUN, SeqCst);
                // Si el enlace sigue caducado, se pedirá uno nuevo (se abre el navegador).
                t.shared.retried.store(true, SeqCst);
                t.shared.browser_opened.store(false, SeqCst);
                t.shared.state.store(QUEUED, SeqCst);
            }
        }
    }

    pub fn cancel(&self, id: u64) {
        for t in self.tasks.lock().unwrap().iter().filter(|t| t.id == id) {
            match t.shared.state.load(SeqCst) {
                QUEUED | PAUSED | EXPIRED | WAITING => {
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

    // ------------------------------------------------------------------------
    // Guardado y recuperación del estado
    // ------------------------------------------------------------------------

    /// Guarda la lista de descargas y los ajustes (solo escribe si algo cambió).
    /// El avance real se saca del tamaño del archivo .part al reabrir.
    pub fn save_state(&self) {
        let mut out = String::from("VDM1\n");
        out += &format!("max={}\n", self.max_parallel.load(Relaxed));
        out += &format!("clip={}\n", if self.auto_clip.load(Relaxed) { 1 } else { 0 });
        let dir = self.dir.lock().unwrap().to_string_lossy().to_string();
        out += &format!("dir={}\n", persist::esc(&dir));
        for t in self.tasks.lock().unwrap().iter() {
            let st = t.shared.state.load(SeqCst);
            if st == CANCELED {
                continue;
            }
            let info = t.shared.info.lock().unwrap();
            let filename = info.filename.clone().unwrap_or_default();
            let final_path = info
                .final_path
                .as_ref()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            out += &format!(
                "T\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                t.id,
                if st == DONE { "D" } else { "P" },
                persist::esc(&t.url),
                persist::esc(&t.origin),
                persist::esc(&t.dir.to_string_lossy()),
                persist::esc(&filename),
                persist::esc(&final_path),
                t.shared.total.load(Relaxed),
            );
        }
        let mut last = self.last_saved.lock().unwrap();
        if *last != out {
            persist::write_atomic(&persist::state_path(), &out);
            *last = out;
        }
    }

    /// Recupera las descargas guardadas. Las que estaban a medias quedan en pausa,
    /// listas para pulsar «Reanudar» y seguir desde el .part (o, en torrent, desde lo ya bajado).
    fn load_state(&self) {
        let Ok(text) = std::fs::read_to_string(persist::state_path()) else { return };
        let mut lines = text.lines();
        if lines.next() != Some("VDM1") {
            return;
        }
        let mut max_id = 0u64;
        let mut restored: Vec<Task> = Vec::new();
        for line in lines {
            if let Some(v) = line.strip_prefix("max=") {
                if let Ok(n) = v.parse::<usize>() {
                    self.max_parallel.store(n.clamp(1, 8), Relaxed);
                }
                continue;
            }
            if let Some(v) = line.strip_prefix("clip=") {
                self.auto_clip.store(v == "1", Relaxed);
                continue;
            }
            if let Some(v) = line.strip_prefix("dir=") {
                let d = persist::unesc(v);
                if !d.is_empty() {
                    *self.dir.lock().unwrap() = PathBuf::from(d);
                }
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() != 9 || f[0] != "T" {
                continue;
            }
            let Ok(id) = f[1].parse::<u64>() else { continue };
            let url = persist::unesc(f[3]);
            let origin = {
                let o = persist::unesc(f[4]);
                if o.is_empty() { url.clone() } else { o }
            };
            let dir = PathBuf::from(persist::unesc(f[5]));
            let filename = persist::unesc(f[6]);
            let final_path = persist::unesc(f[7]);
            let total: u64 = f[8].parse().unwrap_or(0);

            let shared = Shared::new();
            {
                let mut i = shared.info.lock().unwrap();
                if !filename.is_empty() {
                    i.filename = Some(filename.clone());
                }
                if !final_path.is_empty() {
                    i.final_path = Some(PathBuf::from(&final_path));
                }
            }

            if f[2] == "D" {
                // Completada: solo se conserva si el archivo (o la carpeta del torrent) todavía existe.
                match std::fs::metadata(&final_path) {
                    Ok(m) if m.is_file() => {
                        shared.downloaded.store(m.len(), Relaxed);
                        shared.total.store(m.len(), Relaxed);
                        shared.state.store(DONE, SeqCst);
                    }
                    Ok(m) if m.is_dir() => {
                        shared.downloaded.store(total, Relaxed);
                        shared.total.store(total, Relaxed);
                        shared.state.store(DONE, SeqCst);
                    }
                    _ => continue,
                }
            } else {
                let part_path = dir.join(format!("{filename}.part"));
                let part_len = if filename.is_empty() {
                    0
                } else {
                    std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0)
                };
                if total > 0 && part_len == total && !final_path.is_empty()
                    && std::fs::rename(&part_path, &final_path).is_ok()
                {
                    // Se había descargado todo pero la app se cerró antes de terminar.
                    shared.downloaded.store(total, Relaxed);
                    shared.total.store(total, Relaxed);
                    shared.state.store(DONE, SeqCst);
                } else {
                    shared.downloaded.store(part_len, Relaxed);
                    shared.total.store(total, Relaxed);
                    shared.state.store(PAUSED, SeqCst);
                }
            }

            max_id = max_id.max(id);
            restored.push(Task { id, url, origin, dir, shared });
        }
        *self.tasks.lock().unwrap() = restored;
        self.next_id.store(max_id + 1, SeqCst);
    }
}

/// Inicia los hilos de fondo: planificador de cola, guardado del estado y monitor del portapapeles.
pub fn start_background(core: Arc<Core>) {
    let c = core.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(300));
        c.tick();
    });

    let s = core.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(500));
        s.save_state();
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
                core.add_clipboard(&text);
            }
        }
    });
}
