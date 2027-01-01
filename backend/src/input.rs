//! Limits on what people can save: text lengths, amounts and links. Bigger
//! than anything honest, small enough that one form can't fill the database
//! or Kevin's context (2027-01-01: a 2 MB pitch was accepted).

use axum::body::Body;
use axum::extract::Request;
use axum::http::{header, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

type Refused = (StatusCode, String);

pub const NAME: usize = 200;
pub const SHORT: usize = 500;
pub const LONG: usize = 10_000;

fn refuse(msg: String) -> Refused {
    (StatusCode::BAD_REQUEST, msg)
}

/// Each text within its limit, or which one isn't.
pub fn texts(fields: &[(&str, Option<&str>, usize)]) -> Result<(), Refused> {
    match fields.iter().find(|(_, v, max)| v.is_some_and(|v| v.chars().count() > *max)) {
        Some((name, _, max)) => Err(refuse(format!("{name} is too long: {max} characters at most."))),
        None => Ok(()),
    }
}

/// A list of short words: sectors, stages, places.
pub fn list(name: &str, items: Option<&[String]>) -> Result<(), Refused> {
    match items {
        Some(l) if l.len() > 100 || l.iter().any(|v| v.chars().count() > NAME) => Err(refuse(format!("{name} has too many or too long entries."))),
        _ => Ok(()),
    }
}

/// A cheque range: nothing negative, the smallest not above the largest.
pub fn cheque(min: Option<i64>, max: Option<i64>) -> Result<(), Refused> {
    if min.is_some_and(|v| v < 0) || max.is_some_and(|v| v < 0) {
        return Err(refuse("Cheque sizes can't be negative.".into()));
    }
    if let (Some(a), Some(b)) = (min, max) {
        if a > b {
            return Err(refuse("The smallest cheque is larger than the largest one.".into()));
        }
    }
    Ok(())
}

pub fn team_size(n: Option<i32>) -> Result<(), Refused> {
    match n {
        Some(n) if !(0..=100_000).contains(&n) => Err(refuse("Team size isn't a valid number.".into())),
        _ => Ok(()),
    }
}

pub fn email(v: Option<&str>) -> Result<(), Refused> {
    match v.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) if v.len() > 254 || !crate::email_check::well_formed(v) => Err(refuse("That doesn't look like an email address.".into())),
        _ => Ok(()),
    }
}

/// Mobile number as digits with the country code: "0043 664…" and "+43 664…"
/// are the same number.
pub fn phone_digits(raw: &str) -> String {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    digits.strip_prefix("00").map(str::to_string).unwrap_or(digits)
}

/// PostgreSQL can't store the NUL character, so every save with one failed
/// with "internal error". Takes the escaped ones out of a JSON body.
fn without_nul(body: &[u8]) -> Option<Vec<u8>> {
    const NUL: &[u8] = b"\\u0000";
    if !body.windows(NUL.len()).any(|w| w == NUL) {
        return None;
    }
    let mut out = Vec::with_capacity(body.len());
    let mut i = 0;
    while i < body.len() {
        if body[i] == b'\\' {
            if body[i..].starts_with(NUL) {
                i += NUL.len();
                continue;
            }
            // An escaped backslash stays with what follows it.
            out.extend_from_slice(&body[i..(i + 2).min(body.len())]);
            i += 2;
            continue;
        }
        out.push(body[i]);
        i += 1;
    }
    Some(out)
}

/// Runs `without_nul` on JSON requests, except webhooks: their signature
/// covers the exact bytes.
pub async fn strip_nul(req: Request, next: Next) -> Response {
    let h = req.headers();
    let json = h.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("application/json"));
    let signed = ["stripe-signature", "x-hub-signature-256", "svix-signature"].iter().any(|n| h.contains_key(*n));
    if !json || signed {
        return next.run(req).await;
    }
    let (mut parts, body) = req.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, 55 * 1024 * 1024).await else {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    };
    let body = match without_nul(&bytes) {
        Some(clean) => {
            parts.headers.insert(header::CONTENT_LENGTH, clean.len().into());
            Body::from(clean)
        }
        None => Body::from(bytes),
    };
    next.run(Request::from_parts(parts, body)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits() {
        assert!(texts(&[("Title", Some("abc"), 3), ("X", None, 1)]).is_ok());
        assert_eq!(texts(&[("Title", Some("abcd"), 3)]).unwrap_err().1, "Title is too long: 3 characters at most.");
        assert!(cheque(Some(5), Some(4)).is_err() && cheque(Some(-1), None).is_err());
        assert!(cheque(Some(4), Some(4)).is_ok() && cheque(None, None).is_ok());
        assert!(team_size(Some(-1)).is_err() && team_size(Some(0)).is_ok());
        assert!(email(Some("a@b.co")).is_ok() && email(Some("")).is_ok() && email(Some("nope")).is_err());
    }

    #[test]
    fn one_number_however_it_is_written() {
        assert_eq!(phone_digits("+1 (202) 555-0100"), "12025550100");
        assert_eq!(phone_digits("001 202 555 0100"), "12025550100");
    }

    #[test]
    fn nul_goes_and_the_rest_stays() {
        assert_eq!(without_nul(br#"{"a":"x\u0000y"}"#).unwrap(), br#"{"a":"xy"}"#);
        // A backslash the user typed, followed by the text u0000.
        assert_eq!(without_nul(br#"{"a":"x\\u0000"}"#).unwrap(), br#"{"a":"x\\u0000"}"#);
        assert!(without_nul(br#"{"a":"plain"}"#).is_none());
    }
}
