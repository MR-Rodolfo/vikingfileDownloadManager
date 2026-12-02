//! Motor de descarga: HTTP/HTTPS con reanudación (Range), pausa y cancelación.
//! Incluye resolvedores para MediaFire, Google Drive y Mega (con descifrado), y delega los
//! torrent/magnet en `torrent.rs`. Para soportar más sitios agrega una función en `resolve()`.
//!
//! Si un enlace caduca (en cualquier sitio), la tarea pasa a `EXPIRED`; al reanudar se
//! prueba otra vez y, si sigue caducado, pasa a `WAITING` (espera un enlace nuevo del
//! mismo archivo y continúa desde el `.part`).

use crate::mega;
use crate::util::*;
use reqwest::blocking::Client;
use reqwest::header::{CONTENT_DISPOSITION, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const QUEUED: u8 = 0;
pub const CONNECTING: u8 = 1;
pub const DOWNLOADING: u8 = 2;
pub const PAUSED: u8 = 3;
pub const DONE: u8 = 4;
pub const ERROR: u8 = 5;
pub const CANCELED: u8 = 6;
pub const EXPIRED: u8 = 7;
pub const WAITING: u8 = 8;

pub const CTRL_RUN: u8 = 0;
pub const CTRL_PAUSE: u8 = 1;
pub const CTRL_CANCEL: u8 = 2;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) VikingDownloadManager/0.1";

#[derive(Default)]
pub struct Info {
    pub filename: Option<String>,
    pub final_path: Option<PathBuf>,
    pub error: Option<String>,
}

pub struct Shared {
    pub state: AtomicU8,
    pub ctrl: AtomicU8,
    pub downloaded: AtomicU64,
    pub total: AtomicU64,
    pub speed: AtomicU64,
    /// El usuario pidió reanudar: si el enlace vuelve a fallar por caducidad, se pide uno nuevo.
    pub retried: AtomicBool,
    /// Ya se abrió el navegador para pedir el enlace nuevo.
    pub browser_opened: AtomicBool,
    pub info: Mutex<Info>,
}

impl Shared {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: AtomicU8::new(QUEUED),
            ctrl: AtomicU8::new(CTRL_RUN),
            downloaded: AtomicU64::new(0),
            total: AtomicU64::new(0),
            speed: AtomicU64::new(0),
            retried: AtomicBool::new(false),
            browser_opened: AtomicBool::new(false),
            info: Mutex::new(Info::default()),
        })
    }
}

pub(crate) enum Outcome {
    Done,
    Paused,
    Canceled,
    Expired,
}

pub fn remove_part(dir: &Path, filename: &Option<String>) {
    if let Some(n) = filename {
        let _ = fs::remove_file(dir.join(format!("{n}.part")));
    }
}

/// Lanza la descarga en un hilo propio.
pub fn spawn(shared: Arc<Shared>, url: String, dir: PathBuf) {
    std::thread::spawn(move || {
        let res = if crate::links::is_torrent(&url) {
            run_torrent(&shared, &url, &dir)
        } else {
            download(&shared, &url, &dir)
        };
        match res {
            Ok(Outcome::Done) => shared.state.store(DONE, Ordering::SeqCst),
            Ok(Outcome::Paused) => shared.state.store(PAUSED, Ordering::SeqCst),
            Ok(Outcome::Canceled) => shared.state.store(CANCELED, Ordering::SeqCst),
            Ok(Outcome::Expired) => {
                {
                    let mut i = shared.info.lock().unwrap();
                    if i.error.is_none() {
                        i.error = Some("El enlace caducó o ya no es válido.".to_string());
                    }
                }
                if shared.retried.swap(false, Ordering::SeqCst) {
                    shared.browser_opened.store(false, Ordering::SeqCst);
                    shared.state.store(WAITING, Ordering::SeqCst);
                } else {
                    shared.state.store(EXPIRED, Ordering::SeqCst);
                }
            }
            Err(e) => {
                shared.info.lock().unwrap().error = Some(e);
                shared.state.store(ERROR, Ordering::SeqCst);
            }
        }
        shared.speed.store(0, Ordering::Relaxed);
    });
}

#[cfg(feature = "torrent")]
fn run_torrent(shared: &Shared, url: &str, dir: &Path) -> Result<Outcome, String> {
    crate::torrent::run(shared, url, dir)
}

#[cfg(not(feature = "torrent"))]
fn run_torrent(shared: &Shared, url: &str, dir: &Path) -> Result<Outcome, String> {
    let _ = (shared, url, dir);
    Err("Esta versión se compiló sin soporte torrent. Vuelve a compilar con \
         la característica `torrent` (ver compilador/COMO_COMPILAR.txt)."
        .to_string())
}

/// Resultado de resolver un enlace: la URL directa y, si hace falta, cómo descifrarla.
struct Resolved {
    url: String,
    mega: Option<mega::MegaKey>,
    /// Nombre de archivo conocido de antemano (Mega).
    name: Option<String>,
}

fn download(shared: &Shared, url: &str, dir: &Path) -> Result<Outcome, String> {
    fs::create_dir_all(dir).map_err(|e| format!("No se pudo crear la carpeta: {e}"))?;

    let client = Client::builder()
        .user_agent(UA)
        .connect_timeout(Duration::from_secs(20))
        .timeout(None::<Duration>)
        .build()
        .map_err(|e| e.to_string())?;

    let resolved = resolve(&client, url)?;
    let direct = resolved.url.clone();

    if shared.ctrl.load(Ordering::Relaxed) == CTRL_CANCEL {
        return Ok(Outcome::Canceled);
    }
    if shared.ctrl.load(Ordering::Relaxed) == CTRL_PAUSE {
        return Ok(Outcome::Paused);
    }

    let mut name = shared.info.lock().unwrap().filename.clone();
    let mut retried = false;

    // Conexión (con Range si ya hay un .part de una sesión anterior).
    let (mut resp, part_len) = loop {
        let part_len = name
            .as_ref()
            .map(|n| {
                fs::metadata(dir.join(format!("{n}.part")))
                    .map(|m| m.len())
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        let mut req = client.get(&direct);
        if part_len > 0 {
            req = req.header(RANGE, format!("bytes={part_len}-"));
        }
        let resp = req
            .send()
            .map_err(|e| format!("No se pudo conectar: {e}"))?;
        if resp.status().as_u16() == 416 && part_len > 0 && !retried {
            retried = true;
            remove_part(dir, &name);
            continue;
        }
        // 509 = límite de transferencia agotado (Mega y otros): no es un enlace caducado.
        if resp.status().as_u16() == 509 {
            return Err("Se agotó el límite de transferencia del servidor (error 509). \
                        Espera unas horas o cambia de red/IP y pulsa Reintentar."
                .to_string());
        }
        // Enlace caducado, sin permiso o ya inexistente (en cualquier sitio, cada servidor
        // avisa con un código distinto: 400, 401, 403, 404, 410...): se pedirá uno nuevo.
        // Se excluye 429 (demasiadas peticiones), que no significa que el enlace caducó.
        if resp.status().is_client_error() && resp.status().as_u16() != 429 {
            return Ok(Outcome::Expired);
        }
        if !resp.status().is_success() {
            return Err(format!("El servidor respondió con error {}", resp.status()));
        }
        break (resp, part_len);
    };

    let partial = resp.status().as_u16() == 206;

    let is_html = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|c| c.to_ascii_lowercase().starts_with("text/html"))
        .unwrap_or(false);
    if is_html {
        // Si ya había una descarga empezada, lo normal es que el enlace haya caducado.
        if name.is_some() {
            return Ok(Outcome::Expired);
        }
        return Err("El enlace devuelve una página web, no un archivo (puede requerir \
                    inicio de sesión/captcha, haber expirado o no estar soportado aún)."
            .to_string());
    }

    // Nombre de archivo (solo la primera vez).
    if name.is_none() {
        let fname = resolved
            .name
            .clone()
            .or_else(|| {
                resp.headers()
                    .get(CONTENT_DISPOSITION)
                    .and_then(|v| v.to_str().ok())
                    .and_then(parse_content_disposition)
            })
            .or_else(|| {
                resp.url()
                    .path_segments()
                    .and_then(|s| s.last())
                    .map(percent_decode)
            })
            .unwrap_or_default();
        let fname = sanitize_filename(&fname);
        let final_path = unique_path(dir, &fname);
        let n = final_path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or(fname);
        {
            let mut i = shared.info.lock().unwrap();
            i.filename = Some(n.clone());
            i.final_path = Some(final_path);
        }
        name = Some(n);
    }
    let name = name.unwrap();
    let part_path = dir.join(format!("{name}.part"));
    let final_path = shared
        .info
        .lock()
        .unwrap()
        .final_path
        .clone()
        .unwrap_or_else(|| dir.join(&name));

    let start = if partial { part_len } else { 0 };
    let total = if partial {
        resp.headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.rsplit('/').next())
            .and_then(|t| t.trim().parse::<u64>().ok())
            .or_else(|| resp.content_length().map(|l| l + start))
            .unwrap_or(0)
    } else {
        resp.content_length().unwrap_or(0)
    };

    // Seguridad: si el enlace nuevo es de otro archivo (otro tamaño), no se toca lo ya descargado.
    let prev_total = shared.total.load(Ordering::Relaxed);
    if part_len > 0 && prev_total > 0 && total > 0 && prev_total != total {
        shared.info.lock().unwrap().error = Some(format!(
            "Ese enlace es de otro archivo (pesa {} y se esperaban {}). Lo ya descargado no se tocó.",
            fmt_bytes(total),
            fmt_bytes(prev_total)
        ));
        return Ok(Outcome::Expired);
    }

    let opened = if partial && start > 0 {
        OpenOptions::new().append(true).open(&part_path)
    } else {
        File::create(&part_path)
    };
    let mut file = opened.map_err(|e| format!("No se pudo abrir el archivo: {e}"))?;

    let mut done = start;
    shared.downloaded.store(done, Ordering::Relaxed);
    shared.total.store(total, Ordering::Relaxed);
    shared.state.store(DOWNLOADING, Ordering::SeqCst);
    shared.retried.store(false, Ordering::SeqCst);

    // Mega: el contenido llega cifrado; se descifra al vuelo desde la posición `start`.
    let mut cipher = resolved.mega.as_ref().map(|k| mega::new_cipher(k, start));

    let mut buf = vec![0u8; 64 * 1024];
    let mut last_t = Instant::now();
    let mut last_b = done;

    loop {
        match shared.ctrl.load(Ordering::Relaxed) {
            CTRL_PAUSE => {
                let _ = file.flush();
                return Ok(Outcome::Paused);
            }
            CTRL_CANCEL => {
                drop(file);
                let _ = fs::remove_file(&part_path);
                return Ok(Outcome::Canceled);
            }
            _ => {}
        }

        let n = resp
            .read(&mut buf)
            .map_err(|e| format!("Error de red: {e}"))?;
        if n == 0 {
            break;
        }
        if let Some(c) = cipher.as_mut() {
            mega::apply(c, &mut buf[..n]);
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("Error al escribir en disco: {e}"))?;
        done += n as u64;
        shared.downloaded.store(done, Ordering::Relaxed);

        let el = last_t.elapsed();
        if el >= Duration::from_millis(500) {
            let sp = (done - last_b) as f64 / el.as_secs_f64();
            shared.speed.store(sp as u64, Ordering::Relaxed);
            last_t = Instant::now();
            last_b = done;
        }
    }

    file.flush().map_err(|e| e.to_string())?;
    drop(file);

    if total > 0 && done < total {
        return Err("La descarga terminó incompleta; pulsa Reintentar para continuar.".to_string());
    }
    fs::rename(&part_path, &final_path)
        .map_err(|e| format!("No se pudo finalizar el archivo: {e}"))?;
    shared.downloaded.store(done, Ordering::Relaxed);
    if total == 0 {
        shared.total.store(done, Ordering::Relaxed);
    }
    Ok(Outcome::Done)
}

// ----------------------------------------------------------------------------
// Resolvedores de enlaces
// ----------------------------------------------------------------------------

/// Convierte el enlace pegado en un enlace directo de descarga.
fn resolve(client: &Client, url: &str) -> Result<Resolved, String> {
    let lower = url.to_ascii_lowercase();

    if crate::links::is_mega(url) {
        let m = mega::resolve(client, url)?;
        return Ok(Resolved { url: m.url, mega: Some(m.key), name: m.name });
    }

    if lower.contains("mediafire.com/")
        && (lower.contains("/file/") || lower.contains("/view/") || lower.contains("/file_premium/"))
    {
        let html = client
            .get(url)
            .send()
            .and_then(|r| r.text())
            .map_err(|e| format!("No se pudo leer la página de MediaFire: {e}"))?;
        let direct = extract_mediafire(&html).ok_or_else(|| {
            "No se encontró el enlace directo en MediaFire (¿archivo eliminado o con captcha?)."
                .to_string()
        })?;
        return Ok(Resolved { url: direct, mega: None, name: None });
    }

    // Google Drive: el enlace ya viene convertido a drive.usercontent.google.com/download.
    // En archivos grandes Drive muestra una página de aviso (antivirus); se lee su formulario
    // y se continúa, igual que al pulsar «Descargar de todos modos» en el navegador.
    if lower.contains("drive.usercontent.google.com/download") || lower.contains("drive.google.com/uc") {
        let direct = resolve_drive(client, url)?;
        return Ok(Resolved { url: direct, mega: None, name: None });
    }

    // Aquí se pueden añadir más sitios.
    Ok(Resolved { url: url.to_string(), mega: None, name: None })
}

/// Comprueba el enlace de Google Drive: si ya es el archivo, lo deja igual; si es la página de
/// aviso de archivos grandes, devuelve el enlace de confirmación; si es privado o tiene el
/// límite de descargas agotado, explica el motivo. No salta inicios de sesión ni límites.
fn resolve_drive(client: &Client, url: &str) -> Result<String, String> {
    let resp = client
        .get(url)
        .send()
        .map_err(|e| format!("No se pudo conectar con Google Drive: {e}"))?;
    let status = resp.status().as_u16();
    if matches!(status, 401 | 403 | 404) {
        return Err(format!(
            "Google Drive: el archivo no existe o no es público (error {status}). \
             Compártelo como «Cualquier persona con el enlace»."
        ));
    }
    let is_html = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|c| c.to_ascii_lowercase().starts_with("text/html"))
        .unwrap_or(false);
    if !is_html {
        // Ya es el archivo (la descarga real la hace el motor principal).
        return Ok(url.to_string());
    }
    let html = resp
        .text()
        .map_err(|e| format!("No se pudo leer la respuesta de Google Drive: {e}"))?;
    if let Some(u) = drive_confirm_url(&html) {
        return Ok(u);
    }
    let low = html.to_lowercase();
    if low.contains("too many users") || low.contains("demasiados usuarios") {
        return Err("Google Drive: este archivo superó su límite de descargas por ahora. \
                    Prueba más tarde o haz una copia en tu propio Drive."
            .to_string());
    }
    if low.contains("accounts.google.com") || low.contains("sign in") || low.contains("iniciar sesi") {
        return Err("Google Drive: el archivo no es público (pide iniciar sesión). \
                    Compártelo como «Cualquier persona con el enlace»."
            .to_string());
    }
    Err("Google Drive devolvió una página en lugar del archivo. Comprueba que esté \
         compartido como «Cualquier persona con el enlace»."
        .to_string())
}

/// Lee el formulario `download-form` de la página de aviso de Drive y arma el enlace de descarga.
fn drive_confirm_url(html: &str) -> Option<String> {
    let pos = html.find("download-form")?;
    let tag_start = html[..pos].rfind("<form")?;
    let tag_end = html[tag_start..].find('>')? + tag_start;
    let form_end = html[tag_end..]
        .find("</form>")
        .map(|i| tag_end + i)
        .unwrap_or(html.len());
    let action = drive_attr(&html[tag_start..tag_end], "action")?;
    // Solo se sigue si el formulario apunta a Google.
    if !(action.starts_with("https://drive.usercontent.google.com/")
        || action.starts_with("https://drive.google.com/")
        || action.starts_with("https://docs.google.com/"))
    {
        return None;
    }
    let mut out = action;
    let mut sep = if out.contains('?') { '&' } else { '?' };
    let mut rest = &html[tag_end..form_end];
    while let Some(i) = rest.find("<input") {
        let after = &rest[i..];
        let end = after.find('>').unwrap_or(after.len());
        let tag = &after[..end];
        if let (Some(n), Some(v)) = (drive_attr(tag, "name"), drive_attr(tag, "value")) {
            out.push(sep);
            sep = '&';
            out.push_str(&url_encode_part(&n));
            out.push('=');
            out.push_str(&url_encode_part(&v));
        }
        rest = &after[end..];
    }
    Some(out)
}

/// Valor de un atributo HTML (`nombre="valor"`) dentro de una etiqueta.
fn drive_attr(tag: &str, name: &str) -> Option<String> {
    let key = format!("{name}=\"");
    let i = tag.find(&key)? + key.len();
    let end = tag[i..].find('"')? + i;
    Some(tag[i..end].replace("&amp;", "&"))
}

fn url_encode_part(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn extract_mediafire(html: &str) -> Option<String> {
    // Formato nuevo: enlace ofuscado en base64.
    let key = "data-scrambled-url=\"";
    if let Some(i) = html.find(key) {
        let rest = &html[i + key.len()..];
        if let Some(end) = rest.find('"') {
            if let Some(bytes) = base64_decode(&rest[..end]) {
                if let Ok(s) = String::from_utf8(bytes) {
                    if s.starts_with("http") {
                        return Some(s);
                    }
                }
            }
        }
    }
    // Formato clásico: href directo.
    let key = "https://download";
    if let Some(i) = html.find(key) {
        let rest = &html[i..];
        let end = rest.find(|c: char| c == '"' || c == '\'' || c == '<' || c == ' ')?;
        return Some(rest[..end].replace("&amp;", "&"));
    }
    None
}

fn parse_content_disposition(v: &str) -> Option<String> {
    let lower = v.to_ascii_lowercase();
    if let Some(i) = lower.find("filename*=") {
        let rest = v[i + 10..].split(';').next()?.trim();
        if let Some(p) = rest.rfind('\'') {
            return Some(percent_decode(rest[p + 1..].trim_matches('"')));
        }
    }
    if let Some(i) = lower.find("filename=") {
        let val = v[i + 9..].split(';').next()?.trim().trim_matches('"');
        if !val.is_empty() {
            return Some(percent_decode(val));
        }
    }
    None
}
