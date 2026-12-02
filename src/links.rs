//! Reconocimiento de enlaces: http(s), magnet (torrent), Mega, archivos .torrent del equipo
//! y enlaces escritos sin "https://".
//! También convierte enlaces de páginas públicas (Google Drive, Dropbox, GitHub, Pixeldrain)
//! en enlaces directos de descarga. No salta inicios de sesión ni captchas: solo funciona con
//! archivos que cualquiera puede descargar.

/// Sitios que se reconocen aunque el enlace se haya copiado sin "https://".
const KNOWN_HOSTS: &[&str] = &[
    "www.",
    "mega.nz/",
    "mega.co.nz/",
    "mediafire.com/",
    "drive.google.com/",
    "dropbox.com/",
    "github.com/",
    "gofile.io/",
    "pixeldrain.com/",
];

/// Devuelve el enlace listo para descargar, o `None` si el texto no parece un enlace.
///
/// - `magnet:?xt=urn:...` se acepta tal cual (torrent).
/// - `file:///...torrent` es un archivo .torrent elegido desde el equipo.
/// - `http://` y `https://` se aceptan (y los de Drive/Dropbox/GitHub/Pixeldrain se convierten
///   en enlace directo).
/// - Sin protocolo (`mega.nz/file/...`, `www.sitio.com/archivo.zip`) se le antepone `https://`.
///   Al copiar (`from_clipboard`) solo se aceptan sitios conocidos, para no agregar basura;
///   al pegar a mano se acepta cualquier `dominio.com/ruta`.
pub fn normalize_link(tok: &str, from_clipboard: bool) -> Option<String> {
    let lower = tok.to_ascii_lowercase();
    if lower.starts_with("magnet:?") && lower.contains("xt=") {
        return Some(tok.to_string());
    }
    if lower.starts_with("file:///") && lower.ends_with(".torrent") {
        return Some(tok.to_string());
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return if tok.len() >= 10 { Some(direct_link(tok)) } else { None };
    }
    let known = KNOWN_HOSTS.iter().any(|h| lower.starts_with(h));
    if (known || (!from_clipboard && looks_like_domain_path(&lower))) && tok.len() >= 8 {
        return Some(direct_link(&format!("https://{tok}")));
    }
    None
}

fn looks_like_domain_path(l: &str) -> bool {
    let Some((host, _path)) = l.split_once('/') else { return false };
    let host = host.split(':').next().unwrap_or("");
    if !host.contains('.') || host.starts_with('.') || host.ends_with('.') {
        return false;
    }
    if !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') {
        return false;
    }
    host.rsplit('.')
        .next()
        .map(|t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_alphabetic()))
        .unwrap_or(false)
}

fn id_chars(s: &str) -> String {
    s.chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect()
}

/// Identificador de un archivo de Google Drive (`/file/d/ID` o `id=ID`).
fn drive_id(url: &str) -> Option<String> {
    if let Some(i) = url.find("/file/d/") {
        let id = id_chars(&url[i + 8..]);
        if id.len() > 10 {
            return Some(id);
        }
    }
    if let Some(i) = url.find("id=") {
        let id = id_chars(&url[i + 3..]);
        if id.len() > 10 {
            return Some(id);
        }
    }
    None
}

/// Convierte enlaces de página de algunos sitios públicos en enlaces directos de descarga.
/// Si el archivo es privado o pide iniciar sesión, el servidor devolverá una página web y la
/// app avisará con un error (no se intenta saltar nada).
fn direct_link(url: &str) -> String {
    let lower = url.to_ascii_lowercase();

    // Google Drive: archivos compartidos con "cualquier persona con el enlace".
    if lower.contains("drive.google.com/") || lower.contains("docs.google.com/uc") {
        if let Some(id) = drive_id(url) {
            return format!(
                "https://drive.usercontent.google.com/download?id={id}&export=download&confirm=t"
            );
        }
    }

    // Dropbox: dl=1 pide la descarga directa.
    if lower.contains("dropbox.com/") && !lower.contains("dl=1") {
        return if lower.contains("dl=0") {
            url.replace("dl=0", "dl=1")
        } else if url.contains('?') {
            format!("{url}&dl=1")
        } else {
            format!("{url}?dl=1")
        };
    }

    // GitHub: .../blob/rama/ruta  ->  raw.githubusercontent.com/.../rama/ruta
    if let Some(rest) = url.strip_prefix("https://github.com/") {
        let p: Vec<&str> = rest.splitn(5, '/').collect();
        if p.len() == 5 && p[2] == "blob" {
            let path = p[4].split(|c: char| c == '?' || c == '#').next().unwrap_or("");
            return format!("https://raw.githubusercontent.com/{}/{}/{}/{}", p[0], p[1], p[3], path);
        }
    }

    // Pixeldrain: /u/ID  ->  /api/file/ID?download
    if let Some(i) = lower.find("pixeldrain.com/u/") {
        let id = id_chars(&url[i + 17..]);
        if !id.is_empty() {
            return format!("https://pixeldrain.com/api/file/{id}?download");
        }
    }

    url.to_string()
}

/// magnet, archivo .torrent del equipo (file:///) o URL de un .torrent.
pub fn is_torrent(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("magnet:") {
        return true;
    }
    if lower.starts_with("file:///") {
        return lower.ends_with(".torrent");
    }
    lower.starts_with("http")
        && lower
            .split(|c: char| c == '?' || c == '#')
            .next()
            .unwrap_or("")
            .ends_with(".torrent")
}

pub fn is_mega(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("mega.nz/") || lower.contains("mega.co.nz/")
}

/// Torrent y Mega se atienden primero en la cola.
pub fn is_priority(url: &str) -> bool {
    is_torrent(url) || is_mega(url)
}

/// 0 = normal, 1 = torrent, 2 = Mega.
pub fn kind(url: &str) -> u8 {
    if is_torrent(url) {
        1
    } else if is_mega(url) {
        2
    } else {
        0
    }
}
