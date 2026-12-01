//! Reconocimiento de enlaces: http(s), magnet (torrent), Mega y enlaces
//! escritos sin "https://".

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
];

/// Devuelve el enlace listo para descargar, o `None` si el texto no parece un enlace.
///
/// - `magnet:?xt=urn:...` se acepta tal cual (torrent).
/// - `http://` y `https://` se aceptan tal cual.
/// - Sin protocolo (`mega.nz/file/...`, `www.sitio.com/archivo.zip`) se le antepone `https://`.
///   Al copiar (`from_clipboard`) solo se aceptan sitios conocidos, para no agregar basura;
///   al pegar a mano se acepta cualquier `dominio.com/ruta`.
pub fn normalize_link(tok: &str, from_clipboard: bool) -> Option<String> {
    let lower = tok.to_ascii_lowercase();
    if lower.starts_with("magnet:?") && lower.contains("xt=") {
        return Some(tok.to_string());
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return if tok.len() >= 10 { Some(tok.to_string()) } else { None };
    }
    let known = KNOWN_HOSTS.iter().any(|h| lower.starts_with(h));
    if (known || (!from_clipboard && looks_like_domain_path(&lower))) && tok.len() >= 8 {
        return Some(format!("https://{tok}"));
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

/// magnet o archivo .torrent por http(s).
pub fn is_torrent(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("magnet:") {
        return true;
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
