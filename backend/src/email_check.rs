//! Free checks on the emails of contacts outside metatron (2026-12-14):
//! the address is well formed, its domain takes mail (MX, or an A record as
//! the mail standard allows), and it never bounced for good. Uses the
//! server's own DNS, so no outside service sees the addresses.
//!
//! A background task checks new addresses, and each one again after 30 days.
//! Intros skip addresses that fail.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use hickory_resolver::error::ResolveErrorKind;
use hickory_resolver::proto::op::ResponseCode;
use hickory_resolver::TokioAsyncResolver;
use uuid::Uuid;

use crate::state::AppState;

const BATCH: i64 = 300;

/// Statuses that mean "don't send here".
pub const BAD: &[&str] = &["invalid", "no_mail", "bounced"];

/// A plain, sendable address: one @, something before it, a dotted domain.
pub fn well_formed(email: &str) -> bool {
    let e = email.trim();
    let Some((local, domain)) = e.split_once('@') else { return false };
    !local.is_empty()
        && local.len() <= 64
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains("..")
        && e.chars().all(|c| c.is_ascii_graphic())
        && domain.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// Some(true) when the domain takes mail, Some(false) when it can't,
/// None when DNS didn't answer (checked again next round).
async fn domain_takes_mail(resolver: &TokioAsyncResolver, domain: &str) -> Option<bool> {
    let fqdn = format!("{domain}.");
    match resolver.mx_lookup(fqdn.as_str()).await {
        // A "null MX" (one record pointing at ".") says the domain takes no mail.
        Ok(mx) => Some(mx.iter().any(|r| !r.exchange().is_root())),
        Err(e) => match e.kind() {
            ResolveErrorKind::NoRecordsFound { response_code, .. } if *response_code == ResponseCode::NXDomain => Some(false),
            // No MX: mail goes to the domain's own address, if it has one.
            ResolveErrorKind::NoRecordsFound { .. } => match resolver.lookup_ip(fqdn.as_str()).await {
                Ok(ips) => Some(ips.iter().next().is_some()),
                Err(e) if matches!(e.kind(), ResolveErrorKind::NoRecordsFound { .. }) => Some(false),
                Err(_) => None,
            },
            _ => None,
        },
    }
}

async fn bounced(state: &AppState, email: &str) -> bool {
    sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM email_send_log WHERE LOWER(recipient_email) = LOWER($1) AND bounce_type ILIKE 'permanent')",
    )
    .bind(email.trim())
    .fetch_one(&state.db)
    .await
    .unwrap_or(false)
}

/// One address, now: "ok", one of `BAD`, or None when DNS didn't answer.
pub async fn check_address(state: &AppState, email: &str) -> Option<&'static str> {
    let email = email.trim();
    if !well_formed(email) {
        return Some("invalid");
    }
    if bounced(state, email).await {
        return Some("bounced");
    }
    let resolver = TokioAsyncResolver::tokio_from_system_conf().ok()?;
    let domain = email.rsplit('@').next().unwrap_or_default().to_lowercase();
    domain_takes_mail(&resolver, &domain).await.map(|ok| if ok { "ok" } else { "no_mail" })
}

/// Checks one round of addresses; returns how many were looked at.
async fn check_batch(state: &AppState, resolver: &TokioAsyncResolver) -> usize {
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        r#"SELECT id, email FROM connector_network_contacts
            WHERE NULLIF(TRIM(email), '') IS NOT NULL
              AND (email_checked_at IS NULL OR email_checked_at < NOW() - INTERVAL '30 days')
            ORDER BY email_checked_at NULLS FIRST
            LIMIT $1"#,
    )
    .bind(BATCH)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut domains: HashMap<String, Option<bool>> = HashMap::new();
    for (id, email) in &rows {
        let email = email.trim();
        let status = if !well_formed(email) {
            Some("invalid")
        } else if bounced(state, email).await {
            Some("bounced")
        } else {
            let domain = email.rsplit('@').next().unwrap_or_default().to_lowercase();
            let takes = match domains.get(&domain) {
                Some(v) => *v,
                None => {
                    let v = domain_takes_mail(resolver, &domain).await;
                    domains.insert(domain, v);
                    v
                }
            };
            takes.map(|ok| if ok { "ok" } else { "no_mail" })
        };
        // DNS didn't answer: leave it unchecked for the next round.
        let Some(status) = status else { continue };
        let _ = sqlx::query("UPDATE connector_network_contacts SET email_status = $2, email_checked_at = NOW() WHERE id = $1")
            .bind(id)
            .bind(status)
            .execute(&state.db)
            .await;
    }
    rows.len()
}

pub fn start_task(state: Arc<AppState>) {
    tokio::spawn(async move {
        let resolver = match TokioAsyncResolver::tokio_from_system_conf() {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("email check: no DNS resolver: {e}");
                return;
            }
        };
        // Let the server finish starting first.
        tokio::time::sleep(Duration::from_secs(60)).await;
        loop {
            let n = check_batch(&state, &resolver).await;
            if n > 0 {
                tracing::info!("email check: looked at {n} contact addresses");
            }
            // Keep going while there's a backlog, then once every 6 hours.
            let wait = if n as i64 >= BATCH { 10 } else { 6 * 3600 };
            tokio::time::sleep(Duration::from_secs(wait)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::well_formed;

    #[test]
    fn spots_malformed_addresses() {
        assert!(well_formed("hello@spare.com"));
        assert!(well_formed("zack.s@lux-capital.co.uk"));
        assert!(!well_formed("hello@spare"));
        assert!(!well_formed("hello spare@x.com"));
        assert!(!well_formed("@x.com"));
        assert!(!well_formed("a@@x.com"));
        assert!(!well_formed("a@x..com"));
        assert!(!well_formed("https://lux.com"));
    }
}
