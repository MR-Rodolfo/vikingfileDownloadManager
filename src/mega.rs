//! Descarga de archivos de Mega (mega.nz).
//!
//! Mega cifra los archivos en el navegador. El enlace trae la clave (lo que va después
//! del `#`). Se consulta la API pública para obtener el enlace temporal de descarga y el
//! nombre, y el contenido se descifra (AES-128-CTR) mientras se descarga.
//! Soporta reanudar: el descifrado se coloca en la posición del `.part`.
//!
//! Limitaciones: solo enlaces de archivo (`/file/ID#CLAVE` y el formato viejo `#!ID!CLAVE`).
//! Las carpetas de Mega no están soportadas.

use crate::util::base64_decode;
use aes::cipher::{generic_array::GenericArray, BlockDecrypt, KeyInit, KeyIvInit, StreamCipher, StreamCipherSeek};
use aes::Aes128;
use reqwest::blocking::Client;
use std::time::Duration;

pub type Aes128Ctr = ctr::Ctr128BE<Aes128>;

pub struct MegaKey {
    pub key: [u8; 16],
    pub nonce: [u8; 8],
}

pub struct MegaFile {
    /// Enlace temporal de descarga (cifrado).
    pub url: String,
    pub key: MegaKey,
    pub name: Option<String>,
}

/// Crea el descifrador colocado en `offset` (para reanudar).
pub fn new_cipher(k: &MegaKey, offset: u64) -> Aes128Ctr {
    let mut iv = [0u8; 16];
    iv[..8].copy_from_slice(&k.nonce);
    let mut c = Aes128Ctr::new(&k.key.into(), &iv.into());
    if offset > 0 {
        c.seek(offset);
    }
    c
}

pub fn apply(c: &mut Aes128Ctr, data: &mut [u8]) {
    c.apply_keystream(data);
}

/// Obtiene el enlace de descarga, la clave y el nombre de un enlace de Mega.
pub fn resolve(client: &Client, url: &str) -> Result<MegaFile, String> {
    let (id, key_b64) = parse_link(url)?;
    let kb = base64_decode(&key_b64).ok_or("La clave del enlace de Mega no es válida.")?;
    if kb.len() < 32 {
        return Err("El enlace de Mega está incompleto (falta parte de la clave). \
                    Copia el enlace completo, con el # y la clave."
            .to_string());
    }
    let mut key = [0u8; 16];
    for i in 0..16 {
        key[i] = kb[i] ^ kb[i + 16];
    }
    let mut nonce = [0u8; 8];
    nonce.copy_from_slice(&kb[16..24]);

    let body = format!(r#"[{{"a":"g","g":1,"ssl":1,"p":"{id}"}}]"#);
    let mut text = String::new();
    for attempt in 0..3 {
        text = client
            .post("https://g.api.mega.co.nz/cs")
            .header("Content-Type", "application/json")
            .body(body.clone())
            .send()
            .and_then(|r| r.text())
            .map_err(|e| format!("No se pudo conectar con Mega: {e}"))?;
        if api_error(&text) == Some(-3) && attempt < 2 {
            std::thread::sleep(Duration::from_secs(2));
            continue;
        }
        break;
    }
    if let Some(code) = api_error(&text) {
        return Err(api_message(code));
    }
    let g = json_str(&text, "g").ok_or("Mega no devolvió el enlace de descarga.")?;
    let name = json_str(&text, "at").and_then(|at| attr_name(&at, &key));
    Ok(MegaFile { url: g, key: MegaKey { key, nonce }, name })
}

/// Separa el identificador del archivo y la clave.
fn parse_link(url: &str) -> Result<(String, String), String> {
    if url.contains("/folder/") || url.contains("#F!") {
        return Err("Las carpetas de Mega aún no están soportadas: abre la carpeta y \
                    copia el enlace de cada archivo."
            .to_string());
    }
    let is_key_char = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if let Some(i) = url.find("/file/") {
        let rest = &url[i + 6..];
        let (id, key) = rest
            .split_once('#')
            .ok_or("Al enlace de Mega le falta la clave (la parte después del #).")?;
        let id: String = id.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
        let key: String = key.chars().take_while(|c| is_key_char(*c)).collect();
        if id.is_empty() || key.is_empty() {
            return Err("Enlace de Mega no válido.".to_string());
        }
        return Ok((id, key));
    }
    if let Some(i) = url.find("#!") {
        let mut it = url[i + 2..].splitn(2, '!');
        let id: String = it.next().unwrap_or("").chars().take_while(|c| is_key_char(*c)).collect();
        let key: String = it.next().unwrap_or("").chars().take_while(|c| is_key_char(*c)).collect();
        if id.is_empty() || key.is_empty() {
            return Err("Enlace de Mega no válido.".to_string());
        }
        return Ok((id, key));
    }
    Err("Enlace de Mega no reconocido (debe ser de un archivo).".to_string())
}

/// Mega responde con un número negativo (`[-9]`) cuando hay un error.
fn api_error(t: &str) -> Option<i64> {
    let t = t.trim();
    let t = t.strip_prefix('[').unwrap_or(t);
    let t = t.strip_suffix(']').unwrap_or(t);
    if t.starts_with('-') {
        t.trim().parse::<i64>().ok()
    } else {
        None
    }
}

fn api_message(code: i64) -> String {
    match code {
        -9 => "El archivo de Mega no existe o fue eliminado.".to_string(),
        -16 => "El archivo de Mega fue bloqueado por Mega.".to_string(),
        -17 => "Mega: se agotó el límite de transferencia de tu conexión. \
                Espera unas horas o cambia de red."
            .to_string(),
        -3 | -4 => "Mega está saturado, reintenta en un momento.".to_string(),
        _ => format!("Mega respondió con el error {code}."),
    }
}

/// Descifra los atributos (AES-128-CBC, IV en ceros) y saca el nombre del archivo.
fn attr_name(at_b64: &str, key: &[u8; 16]) -> Option<String> {
    let mut data = base64_decode(at_b64)?;
    if data.is_empty() || data.len() % 16 != 0 {
        return None;
    }
    let cipher = Aes128::new(GenericArray::from_slice(key));
    let mut prev = [0u8; 16];
    for chunk in data.chunks_mut(16) {
        let mut cur = [0u8; 16];
        cur.copy_from_slice(chunk);
        let mut block = GenericArray::clone_from_slice(chunk);
        cipher.decrypt_block(&mut block);
        for i in 0..16 {
            chunk[i] = block[i] ^ prev[i];
        }
        prev = cur;
    }
    let text = String::from_utf8_lossy(&data).to_string();
    let body = text.trim_end_matches('\0').strip_prefix("MEGA")?.to_string();
    json_str(&body, "n")
}

/// Lee el valor de texto de una clave de un JSON simple (sin depender de serde).
fn json_str(text: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\":\"");
    let start = text.find(&pat)? + pat.len();
    let mut out = String::new();
    let mut chars = text[start..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                '/' => out.push('/'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'u' => {
                    let h: String = chars.by_ref().take(4).collect();
                    let mut cp = u32::from_str_radix(&h, 16).ok()?;
                    if (0xD800..0xDC00).contains(&cp) {
                        let mut ahead = chars.clone();
                        if ahead.next() == Some('\\') && ahead.next() == Some('u') {
                            let h2: String = ahead.by_ref().take(4).collect();
                            if let Ok(lo) = u32::from_str_radix(&h2, 16) {
                                if (0xDC00..0xE000).contains(&lo) {
                                    cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                                    chars = ahead;
                                }
                            }
                        }
                    }
                    out.push(char::from_u32(cp).unwrap_or('?'));
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}
