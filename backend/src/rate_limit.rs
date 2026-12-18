//! Small in-memory counters against password guessing and email flooding
//! (login, 2FA, password reset, sign-up codes). Counts reset when the
//! backend restarts, which is fine for this purpose.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::http::{HeaderMap, StatusCode};

fn table() -> &'static Mutex<HashMap<String, (Instant, u32)>> {
    static T: OnceLock<Mutex<HashMap<String, (Instant, u32)>>> = OnceLock::new();
    T.get_or_init(|| Mutex::new(HashMap::new()))
}

/// How many hits `key` has had in its current window.
pub fn count(key: &str, window: Duration) -> u32 {
    let t = table().lock().unwrap_or_else(|e| e.into_inner());
    match t.get(key) {
        Some((start, n)) if start.elapsed() < window => *n,
        _ => 0,
    }
}

/// Adds one hit for `key` and returns the new count.
pub fn hit(key: &str, window: Duration) -> u32 {
    let mut t = table().lock().unwrap_or_else(|e| e.into_inner());
    if t.len() > 50_000 {
        t.retain(|_, (start, _)| start.elapsed() < Duration::from_secs(3600));
    }
    let e = t.entry(key.to_string()).or_insert((Instant::now(), 0));
    if e.0.elapsed() >= window {
        *e = (Instant::now(), 0);
    }
    e.1 += 1;
    e.1
}

/// True once `key` has reached `max` hits in its window.
pub fn over(key: &str, max: u32, window: Duration) -> bool {
    count(key, window) >= max
}

/// The visitor's IP. Traefik, the first proxy, replaces X-Forwarded-For
/// with the real address, so its first entry can't be faked from outside.
pub fn client_ip(headers: &HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| headers.get("x-real-ip").and_then(|v| v.to_str().ok()).map(str::to_string))
        .unwrap_or_else(|| "unknown".to_string())
}

pub fn too_many(msg: &str) -> (StatusCode, String) {
    (StatusCode::TOO_MANY_REQUESTS, msg.to_string())
}

pub const MIN15: Duration = Duration::from_secs(15 * 60);
pub const HOUR: Duration = Duration::from_secs(3600);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_blocks() {
        let k = "test:counts_and_blocks";
        assert!(!over(k, 3, MIN15));
        hit(k, MIN15);
        hit(k, MIN15);
        assert!(!over(k, 3, MIN15));
        hit(k, MIN15);
        assert!(over(k, 3, MIN15));
        // A zero-length window always starts fresh.
        assert_eq!(hit("test:fresh", Duration::ZERO), 1);
        assert_eq!(hit("test:fresh", Duration::ZERO), 1);
    }

    #[test]
    fn reads_first_forwarded_ip() {
        let mut h = HeaderMap::new();
        h.insert("x-forwarded-for", "9.9.9.9, 172.18.0.3, 172.18.0.2".parse().unwrap());
        h.insert("x-real-ip", "172.18.0.2".parse().unwrap());
        assert_eq!(client_ip(&h), "9.9.9.9");
        h.remove("x-forwarded-for");
        assert_eq!(client_ip(&h), "172.18.0.2");
    }
}
