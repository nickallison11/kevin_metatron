//! Private deck storage (2026-12-06).
//!
//! Decks, their cover images, and users' logos and icons are kept encrypted on
//! the server's own disk. A stored file is named by a random 32-hex token; the public
//! URL shape stays `{site}/deck/<token>` (cover: `{site}/media/<token>`).
//! Whether a request may read it is decided by `can_view_deck` in Postgres,
//! or by a signed, expiring link (`?t=`) for emailed decks.

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

use crate::state::AppState;

pub const MAX_DECK_BYTES: usize = 52 * 1024 * 1024;

fn dir(state: &AppState) -> PathBuf {
    std::env::var("DECK_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| state.upload_dir.join("private_decks"))
}

/// A private file token: exactly 32 lowercase hex characters.
pub fn is_token(s: &str) -> bool {
    s.len() == 32 && s.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Files on disk are encrypted (AES-256-GCM): MAGIC + 12-byte nonce + ciphertext.
const MAGIC: &[u8; 4] = b"MTD1";

/// A key just for deck files, derived from the app encryption key.
fn file_key(state: &AppState) -> [u8; 32] {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&state.encryption_key).expect("hmac key");
    m.update(b"metatron deck files v1");
    m.finalize().into_bytes().into()
}

fn encrypt(state: &AppState, plain: &[u8]) -> Result<Vec<u8>, String> {
    use aes_gcm::aead::{Aead, KeyInit};
    use rand::RngCore;
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(&file_key(state)).map_err(|e| e.to_string())?;
    let mut nonce = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce);
    let ct = cipher
        .encrypt(aes_gcm::Nonce::from_slice(&nonce), plain)
        .map_err(|e| format!("encrypt: {e}"))?;
    let mut out = Vec::with_capacity(4 + 12 + ct.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

fn decrypt(state: &AppState, data: Vec<u8>) -> Option<Vec<u8>> {
    use aes_gcm::aead::{Aead, KeyInit};
    if !data.starts_with(MAGIC) {
        // Written before encryption (dev only, 2026-12-06).
        return Some(data);
    }
    if data.len() < 4 + 12 + 16 {
        return None;
    }
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(&file_key(state)).ok()?;
    cipher
        .decrypt(aes_gcm::Nonce::from_slice(&data[4..16]), &data[16..])
        .map_err(|e| tracing::error!("deck decrypt failed: {e}"))
        .ok()
}

/// Saves bytes privately (encrypted) and returns the new token.
pub async fn save(state: &AppState, bytes: &[u8]) -> Result<String, String> {
    let d = dir(state);
    tokio::fs::create_dir_all(&d).await.map_err(|e| format!("deck dir: {e}"))?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    let enc = encrypt(state, bytes)?;
    tokio::fs::write(d.join(&token), enc)
        .await
        .map_err(|e| format!("deck write: {e}"))?;
    Ok(token)
}

pub async fn read(state: &AppState, token: &str) -> Option<Vec<u8>> {
    if !is_token(token) {
        return None;
    }
    let data = tokio::fs::read(dir(state).join(token)).await.ok()?;
    decrypt(state, data)
}

/// The stored files (deck, cover, logo, icon) a user owns. Call before deleting the
/// account (the profile row cascades away), then `remove_all`.
pub async fn user_tokens(state: &AppState, user_id: uuid::Uuid) -> Vec<String> {
    let urls: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT unnest(ARRAY[p.pitch_deck_url, p.deck_cover_url, u.logo_url, u.icon_url]) \
         FROM users u LEFT JOIN profiles p ON p.user_id = u.id WHERE u.id = $1",
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();
    urls.into_iter().flatten().filter_map(|u| token_from_url(&u)).collect()
}

pub async fn remove_all(state: &AppState, tokens: &[String]) {
    for t in tokens {
        remove(state, t).await;
    }
}

pub async fn remove(state: &AppState, token: &str) {
    if is_token(token) {
        let _ = tokio::fs::remove_file(dir(state).join(token)).await;
    }
}

/// The token at the end of one of our deck/cover URLs, if it is a private one.
pub fn token_from_url(url: &str) -> Option<String> {
    let last = url.trim_end_matches('/').rsplit('/').next()?;
    let last = last.split('?').next()?;
    is_token(last).then(|| last.to_string())
}

fn mac(state: &AppState, token: &str, expires: i64) -> String {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&state.encryption_key).expect("hmac key");
    m.update(format!("deck:{token}:{expires}").as_bytes());
    hex::encode(m.finalize().into_bytes())
}

/// `?t=<expires>.<sig>` for a link that opens this file until `expires`.
pub fn signed_query(state: &AppState, token: &str, valid_for: chrono::Duration) -> String {
    let expires = (chrono::Utc::now() + valid_for).timestamp();
    format!("t={expires}.{}", mac(state, token, expires))
}

pub fn verify(state: &AppState, token: &str, t: &str) -> bool {
    let Some((exp, sig)) = t.split_once('.') else { return false };
    let Ok(expires) = exp.parse::<i64>() else { return false };
    if expires < chrono::Utc::now().timestamp() {
        return false;
    }
    let expected = mac(state, token, expires);
    // Constant-time compare.
    expected.len() == sig.len()
        && expected.bytes().zip(sig.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}

/// A full URL to `url` (one of our deck URLs) that works for `valid_for`.
pub fn signed_url(state: &AppState, url: &str, valid_for: chrono::Duration) -> String {
    match token_from_url(url) {
        Some(token) => format!("{url}?{}", signed_query(state, &token, valid_for)),
        None => url.to_string(),
    }
}

/// True for a PowerPoint/Office zip (pptx).
pub fn is_pptx(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") && bytes.windows(4).take(4096 * 16).any(|w| w == b"ppt/")
}

/// Converts PPT/PPTX to PDF with the Gotenberg (LibreOffice) container so the
/// deck can be viewed in the browser and read by Kevin.
pub async fn office_to_pdf(state: &AppState, bytes: Vec<u8>, ext: &str) -> Result<Vec<u8>, String> {
    let base = std::env::var("GOTENBERG_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "http://127.0.0.1:3001".into());
    let part = reqwest::multipart::Part::bytes(bytes)
        .file_name(format!("deck.{ext}"))
        .mime_str("application/octet-stream")
        .map_err(|e| e.to_string())?;
    let form = reqwest::multipart::Form::new().part("files", part);
    let r = state
        .http_client
        .post(format!("{}/forms/libreoffice/convert", base.trim_end_matches('/')))
        .multipart(form)
        .timeout(std::time::Duration::from_secs(120))
        .send()
        .await
        .map_err(|e| format!("convert: {e}"))?;
    if !r.status().is_success() {
        return Err(format!("convert: HTTP {}", r.status()));
    }
    let pdf = r.bytes().await.map_err(|e| e.to_string())?;
    if !pdf.starts_with(b"%PDF") {
        return Err("convert: not a PDF".into());
    }
    Ok(pdf.to_vec())
}

/// Turns a shared deck link into a direct download URL, for the hosts we
/// accept: Google Slides, Google Drive, Dropbox, OneDrive. None otherwise.
pub fn direct_download_url(link: &str) -> Option<String> {
    let url = reqwest::Url::parse(link.trim()).ok()?;
    if url.scheme() != "https" {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    let segs: Vec<&str> = url.path_segments().map(|s| s.collect()).unwrap_or_default();
    let id_after = |key: &str| -> Option<String> {
        segs.iter()
            .position(|s| *s == key)
            .and_then(|i| segs.get(i + 1))
            .map(|s| s.to_string())
            .filter(|s| s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') && !s.is_empty())
    };
    let query_id = || {
        url.query_pairs()
            .find(|(k, _)| k == "id")
            .map(|(_, v)| v.to_string())
            .filter(|s| s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') && !s.is_empty())
    };
    match host.as_str() {
        "docs.google.com" => {
            if segs.first() == Some(&"presentation") && segs.get(1) == Some(&"d") && segs.get(2) == Some(&"e") {
                // "Publish to web" link: /presentation/d/e/2PACX…/pub. Google
                // often refuses a PDF for these; intake_link explains if so.
                let id = id_after("e")?;
                Some(format!("https://docs.google.com/presentation/d/e/{id}/pub?output=pdf"))
            } else if segs.first() == Some(&"presentation") {
                let id = id_after("d")?;
                Some(format!("https://docs.google.com/presentation/d/{id}/export/pdf"))
            } else if segs.first() == Some(&"document") {
                let id = id_after("d")?;
                Some(format!("https://docs.google.com/document/d/{id}/export?format=pdf"))
            } else {
                None
            }
        }
        "drive.google.com" => {
            let id = id_after("d").or_else(query_id)?;
            Some(format!("https://drive.google.com/uc?export=download&id={id}"))
        }
        "www.dropbox.com" | "dropbox.com" => {
            let mut u = url.clone();
            let pairs: Vec<(String, String)> = url
                .query_pairs()
                .filter(|(k, _)| k != "dl" && k != "raw")
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            {
                let mut q = u.query_pairs_mut();
                q.clear();
                for (k, v) in &pairs {
                    q.append_pair(k, v);
                }
                q.append_pair("dl", "1");
            }
            Some(u.to_string())
        }
        "1drv.ms" | "onedrive.live.com" => {
            // OneDrive's share API: u! + base64url(link) without padding.
            use base64::Engine;
            let enc = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(link.trim());
            Some(format!("https://api.onedrive.com/v1.0/shares/u!{enc}/root/content"))
        }
        h if h.ends_with(".sharepoint.com") => {
            let mut u = url.clone();
            u.query_pairs_mut().append_pair("download", "1");
            Some(u.to_string())
        }
        _ => None,
    }
}

/// Is this a Google Slides "Publish to web" link?
pub fn is_google_published(link: &str) -> bool {
    link.contains("docs.google.com/presentation/d/e/")
}

/// Is this a Google Docs/Slides/Drive link?
pub fn is_google_link(link: &str) -> bool {
    reqwest::Url::parse(link.trim())
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .is_some_and(|h| h == "docs.google.com" || h == "drive.google.com")
}

/// What to tell a founder when a Google link didn't give us a deck.
pub fn google_link_help(link: &str) -> &'static str {
    if is_google_published(link) {
        "That's a \"Publish to web\" link, which Google won't let me download. In Google Slides, click Share, set General access to \"Anyone with the link\" (Viewer) and send me that link. Or download it as a PDF (File → Download → PDF) and send the file here."
    } else {
        "I couldn't open that Google link. It's probably limited to your organisation or to named people. In Google Slides or Drive, click Share, set General access to \"Anyone with the link\" (Viewer) and send it again. If your company doesn't allow that, download it as a PDF (File → Download → PDF) and send the file here."
    }
}

/// The first deck link in a message, if any.
pub fn find_deck_link(text: &str) -> Option<(String, String)> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| matches!(c, '<' | '>' | '(' | ')' | ',' | '"' | '\'')))
        .filter(|w| w.starts_with("https://"))
        .find_map(|w| direct_download_url(w).map(|d| (w.to_string(), d)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens() {
        let t = uuid::Uuid::new_v4().simple().to_string();
        assert!(is_token(&t));
        assert!(!is_token("QmYwAPJzv5CZsnA625s3Xf2nemtYgPpHdWEz79ojWnPbdG"));
        assert_eq!(token_from_url(&format!("https://kevin.metatron.id/deck/{t}")), Some(t.clone()));
        assert_eq!(token_from_url(&format!("https://kevin.metatron.id/deck/{t}?t=1.ab")), Some(t));
    }

    #[test]
    fn magic_is_not_pdf() {
        assert!(!MAGIC.starts_with(b"%PDF"));
    }

    #[test]
    fn links() {
        assert_eq!(
            direct_download_url("https://docs.google.com/presentation/d/1AbC_d-9/edit?usp=sharing").as_deref(),
            Some("https://docs.google.com/presentation/d/1AbC_d-9/export/pdf")
        );
        assert_eq!(
            direct_download_url("https://drive.google.com/file/d/XyZ123/view?usp=drive_link").as_deref(),
            Some("https://drive.google.com/uc?export=download&id=XyZ123")
        );
        assert_eq!(
            direct_download_url("https://www.dropbox.com/scl/fi/abc/deck.pdf?rlkey=k1&dl=0").as_deref(),
            Some("https://www.dropbox.com/scl/fi/abc/deck.pdf?rlkey=k1&dl=1")
        );
        assert!(direct_download_url("https://1drv.ms/b/s!Abc").unwrap().starts_with("https://api.onedrive.com/v1.0/shares/u!"));
        assert_eq!(
            direct_download_url("https://docs.google.com/presentation/d/e/2PACX-1vAb_c/pub?start=false").as_deref(),
            Some("https://docs.google.com/presentation/d/e/2PACX-1vAb_c/pub?output=pdf")
        );
        assert!(is_google_published("https://docs.google.com/presentation/d/e/2PACX-1vAb_c/pub"));
        assert!(!is_google_published("https://docs.google.com/presentation/d/1AbC/edit"));
        assert!(is_google_link("https://drive.google.com/file/d/XyZ/view"));
        assert!(!is_google_link("https://www.dropbox.com/s/x/deck.pdf"));
        assert!(direct_download_url("https://evil.example.com/deck.pdf").is_none());
        assert!(direct_download_url("http://docs.google.com/presentation/d/1/edit").is_none());
        assert!(find_deck_link("here's my deck: https://docs.google.com/presentation/d/1AbC/edit, thanks").is_some());
    }
}
