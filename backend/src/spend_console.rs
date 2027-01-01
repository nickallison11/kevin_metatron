//! Kevin Spend Console (2026-12-15): what's left with each AI and data
//! provider, checked every 15 minutes, with an email to Nick when a balance
//! drops under his warning limit. Nick only sets the limits (admin page).
//!
//! - Claude: no balance API. Balance = Nick's starting figure + top-ups from
//!   receipts − spend since then: past days on every key from the Anthropic
//!   Admin API cost report (`ANTHROPIC_ADMIN_KEY`, whole UTC days only), today
//!   from Kevin's own records. The figure errs low, never high.
//! - Gemini: no balance API. Same sum, with spend from Kevin's own `llm_usage`
//!   in both environments (one key, one Google account).
//! - Monid: `GET /v1/wallet/balance`.
//! - ElevenLabs: characters left this month (`ELEVENLABS_ADMIN_KEY`, user read).
//!
//! Top-ups arrive as receipts forwarded by a Gmail filter to
//! receipts@mail.metatron.id (Cloudflare Worker → /kevin/inbound-email →
//! `process_receipt`). Alerts go out from production, or from dev while
//! `SPEND_ALERTS=1` is set there.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Datelike, TimeZone, Utc};
use serde::Serialize;
use serde_json::{json, Value};

use crate::state::AppState;

const ALERT_TO: &str = "nick@metatron.id";
const CHECK_EVERY: Duration = Duration::from_secs(15 * 60);
const REMIND_EVERY_HOURS: i64 = 24;
const LIMIT_ALERT_SHARE: f64 = 0.8;

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().trim_matches('"').to_string()).filter(|v| !v.is_empty())
}

fn is_dev(state: &AppState) -> bool {
    state.frontend_url.contains("dev.") || state.frontend_url.contains("localhost")
}

fn alerts_enabled(state: &AppState) -> bool {
    !is_dev(state) || env("SPEND_ALERTS").as_deref() == Some("1")
}

/// The other environment's backend, to add its Gemini spend.
fn other_backend(state: &AppState) -> &'static str {
    if is_dev(state) {
        "https://api.metatron.id"
    } else {
        "https://dev-api.metatron.id"
    }
}

pub fn start_task(state: Arc<AppState>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(30)).await;
        loop {
            refresh(&state).await;
            admin_key_reminder(&state).await;
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

/// The Anthropic admin key (Spend Console's Claude reading) expires on
/// 2027-12-12 (Nick, 2026-12-17). Env ANTHROPIC_ADMIN_KEY_EXPIRES (YYYY-MM-DD)
/// after a new key is made.
const ADMIN_KEY_EXPIRES: &str = "2027-12-12";
/// Days before expiry to send a reminder, each once.
const ADMIN_KEY_REMIND_DAYS: [i64; 3] = [30, 7, 1];

/// The reminder due today, if any: the smallest threshold already reached.
fn admin_key_reminder_due(days_left: i64) -> Option<i64> {
    ADMIN_KEY_REMIND_DAYS.iter().copied().filter(|d| days_left <= *d).min()
}

async fn admin_key_reminder(state: &AppState) {
    if !alerts_enabled(state) {
        return;
    }
    let expires = env("ANTHROPIC_ADMIN_KEY_EXPIRES").unwrap_or_else(|| ADMIN_KEY_EXPIRES.to_string());
    let Ok(date) = chrono::NaiveDate::parse_from_str(expires.trim(), "%Y-%m-%d") else { return };
    let days_left = (date - Utc::now().date_naive()).num_days();
    let Some(threshold) = admin_key_reminder_due(days_left) else { return };
    let key = format!("anthropic_admin_key:{date}:{threshold}");
    let fresh = sqlx::query("INSERT INTO spend_reminders (key) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(&key)
        .execute(&state.db)
        .await
        .map(|r| r.rows_affected() == 1)
        .unwrap_or(false);
    if !fresh {
        return;
    }
    let when = if days_left <= 0 { "has expired".to_string() } else if days_left == 1 { "expires tomorrow".to_string() } else { format!("expires in {days_left} days") };
    let subject = format!("Anthropic admin key {when}");
    let html = format!(
        "<p>The Anthropic admin key the Spend Console uses to read Claude spend {when} ({date}).</p><p>Create a new admin key in the <a href=\"https://console.anthropic.com/settings/admin-keys\">Claude Console</a>, put it in <code>ANTHROPIC_ADMIN_KEY</code> in both .env files, set <code>ANTHROPIC_ADMIN_KEY_EXPIRES</code> to its new expiry date, and restart both backends.</p>"
    );
    email(state, &subject, &html).await;
}

#[derive(sqlx::FromRow, Serialize, Clone)]
pub struct Provider {
    pub provider: String,
    pub warn_at: f64,
    pub monthly_limit: Option<f64>,
    pub anchor_balance: Option<f64>,
    pub anchor_at: Option<DateTime<Utc>>,
    pub balance: Option<f64>,
    pub total: Option<f64>,
    pub month_spend: Option<f64>,
    pub resets_at: Option<DateTime<Utc>>,
    pub plan: Option<String>,
    pub checked_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub low: bool,
    #[serde(skip)]
    pub low_alert_at: Option<DateTime<Utc>>,
    #[serde(skip)]
    pub limit_alert_month: Option<String>,
}

pub async fn providers(db: &sqlx::PgPool) -> Vec<Provider> {
    sqlx::query_as::<_, Provider>(
        "SELECT provider, warn_at::float8 AS warn_at, monthly_limit::float8 AS monthly_limit,
                anchor_balance::float8 AS anchor_balance, anchor_at, balance::float8 AS balance,
                total::float8 AS total, month_spend::float8 AS month_spend, resets_at, plan, checked_at,
                last_error, low, low_alert_at, limit_alert_month
           FROM spend_providers
          ORDER BY array_position(ARRAY['claude','gemini','monid','elevenlabs'], provider)",
    )
    .fetch_all(db)
    .await
    .unwrap_or_default()
}

/// Result of one provider check.
#[derive(Default)]
struct Reading {
    balance: Option<f64>,
    total: Option<f64>,
    month_spend: Option<f64>,
    resets_at: Option<DateTime<Utc>>,
    plan: Option<String>,
}

/// True while this provider is below its "Warn me at" level (set by the
/// 15-minute check). Kevin then saves: Free first, then paid (Nick, 2026-12-17).
pub async fn is_low(db: &sqlx::PgPool, provider: &str) -> bool {
    sqlx::query_scalar("SELECT low FROM spend_providers WHERE provider = $1")
        .bind(provider)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

pub async fn refresh(state: &AppState) {
    record_unlogged_gemini(state).await;
    for p in providers(&state.db).await {
        let reading = match p.provider.as_str() {
            "claude" => claude(state, &p).await,
            "gemini" => gemini(state, &p).await,
            "monid" => monid(state).await,
            "elevenlabs" => elevenlabs(state).await,
            _ => continue,
        };
        let (reading, error) = match reading {
            Ok(r) => (r, None),
            Err(e) => {
                tracing::warn!("spend console {}: {e}", p.provider);
                (Reading::default(), Some(e))
            }
        };
        let _ = sqlx::query(
            "UPDATE spend_providers SET
                balance = COALESCE($2, balance), total = COALESCE($3, total),
                month_spend = COALESCE($4, month_spend), resets_at = COALESCE($5, resets_at),
                plan = COALESCE($6, plan), last_error = $7,
                checked_at = CASE WHEN $7::text IS NULL THEN now() ELSE checked_at END
              WHERE provider = $1",
        )
        .bind(&p.provider)
        .bind(reading.balance)
        .bind(reading.total)
        .bind(reading.month_spend)
        .bind(reading.resets_at)
        .bind(reading.plan)
        .bind(&error)
        .execute(&state.db)
        .await;
    }
    check_alerts(state).await;
}

// ── Providers ───────────────────────────────────────────────────────────────

async fn topups_since(state: &AppState, provider: &str, since: DateTime<Utc>) -> f64 {
    sqlx::query_scalar("SELECT COALESCE(SUM(amount_usd), 0)::float8 FROM spend_topups WHERE provider = $1 AND created_at > $2")
        .bind(provider)
        .bind(since)
        .fetch_one(&state.db)
        .await
        .unwrap_or(0.0)
}

fn month_start_utc(now: DateTime<Utc>) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(now.year(), now.month(), 1, 0, 0, 0).single().unwrap_or(now)
}

fn next_month_start(t: DateTime<Utc>) -> DateTime<Utc> {
    let (y, m) = if t.month() == 12 { (t.year() + 1, 1) } else { (t.year(), t.month() + 1) };
    Utc.with_ymd_and_hms(y, m, 1, 0, 0, 0).single().unwrap_or(t)
}

/// Google resets the AI Studio cap on the 1st, Pacific time (taken as UTC−8).
fn pacific_month_start(now: DateTime<Utc>) -> DateTime<Utc> {
    let pt = now - chrono::Duration::hours(8);
    month_start_utc(pt) + chrono::Duration::hours(8)
}

fn today_start() -> DateTime<Utc> {
    let now = Utc::now();
    Utc.with_ymd_and_hms(now.year(), now.month(), now.day(), 0, 0, 0).single().unwrap_or(now)
}

/// Claude spend since `since`. Anthropic's cost report covers every key but
/// only whole past UTC days (the anchor's day counts in full, so the figure
/// errs low); today comes from Kevin's own records in both environments.
async fn claude_spend_since(state: &AppState, key: &str, since: DateTime<Utc>) -> Result<f64, String> {
    let today = today_start();
    let past = if since < today { anthropic_cost_between(state, key, since, today).await? } else { 0.0 };
    let from = since.max(today);
    let today_part = local_spend_since(&state.db, "anthropic", from).await + other_spend_since(state, "anthropic", from).await;
    Ok(past + today_part)
}

/// Anthropic Admin API cost report, whole UTC days from `since`'s day to `until`.
async fn anthropic_cost_between(state: &AppState, key: &str, since: DateTime<Utc>, until: DateTime<Utc>) -> Result<f64, String> {
    let start = since.date_naive().and_hms_opt(0, 0, 0).map(|d| Utc.from_utc_datetime(&d)).unwrap_or(since);
    let mut total_cents = 0.0;
    let mut page: Option<String> = None;
    for _ in 0..20 {
        let mut req = state
            .http_client
            .get("https://api.anthropic.com/v1/organizations/cost_report")
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .query(&[
                ("starting_at", start.format("%Y-%m-%dT%H:%M:%SZ").to_string()),
                ("ending_at", until.format("%Y-%m-%dT%H:%M:%SZ").to_string()),
                ("bucket_width", "1d".into()),
                ("limit", "31".into()),
            ]);
        if let Some(p) = &page {
            req = req.query(&[("page", p)]);
        }
        let r = req.timeout(Duration::from_secs(30)).send().await.map_err(|e| e.to_string())?;
        let status = r.status();
        let d: Value = r.json().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!("Anthropic cost report {status}: {}", d["error"]["message"].as_str().unwrap_or("")));
        }
        for b in d["data"].as_array().into_iter().flatten() {
            for row in b["results"].as_array().into_iter().flatten() {
                total_cents += row["amount"].as_str().and_then(|s| s.parse::<f64>().ok()).or(row["amount"].as_f64()).unwrap_or(0.0);
            }
        }
        if d["has_more"].as_bool() == Some(true) {
            page = d["next_page"].as_str().map(String::from);
            if page.is_none() {
                break;
            }
        } else {
            break;
        }
    }
    Ok(total_cents / 100.0)
}

async fn claude(state: &AppState, p: &Provider) -> Result<Reading, String> {
    let key = env("ANTHROPIC_ADMIN_KEY").ok_or("ANTHROPIC_ADMIN_KEY not set")?;
    let now = Utc::now();
    let month = month_start_utc(now);
    let month_spend = claude_spend_since(state, &key, month).await?;
    let balance = match (p.anchor_balance, p.anchor_at) {
        (Some(b), Some(at)) => {
            let spent = claude_spend_since(state, &key, at).await?;
            Some(b + topups_since(state, "claude", at).await - spent)
        }
        _ => None,
    };
    Ok(Reading { balance, month_spend: Some(month_spend), resets_at: Some(next_month_start(now)), ..Default::default() })
}

/// Gemini spend recorded in this environment's `llm_usage` since `since`.
pub async fn local_spend_since(db: &sqlx::PgPool, provider: &str, since: DateTime<Utc>) -> f64 {
    sqlx::query_scalar("SELECT COALESCE(SUM(cost_usd), 0)::float8 FROM llm_usage WHERE provider = $1 AND created_at > $2")
        .bind(provider)
        .bind(since)
        .fetch_one(db)
        .await
        .unwrap_or(0.0)
}

/// The other environment's spend (0 when it doesn't answer, e.g. before this
/// code is deployed there).
async fn other_spend_since(state: &AppState, provider: &str, since: DateTime<Utc>) -> f64 {
    try_other_spend_since(state, provider, since).await.unwrap_or(0.0)
}

/// As `other_spend_since`, but None when the other environment doesn't answer.
async fn try_other_spend_since(state: &AppState, provider: &str, since: DateTime<Utc>) -> Option<f64> {
    let secret = state.cron_secret.as_deref()?;
    let url = format!("{}/cron/spend-since", other_backend(state));
    let r = state
        .http_client
        .get(url)
        .header("x-cron-secret", secret)
        .query(&[("provider", provider.to_string()), ("since", since.to_rfc3339())])
        .timeout(Duration::from_secs(15))
        .send()
        .await;
    match r {
        Ok(r) if r.status().is_success() => r.json::<Value>().await.ok().and_then(|v| v["cost_usd"].as_f64()),
        _ => None,
    }
}

/// When Google last said the prepaid credit is used up (unix seconds, 0 = not
/// since the last check). Set by `alerts`, read by `record_unlogged_gemini`.
static GEMINI_RAN_OUT: AtomicI64 = AtomicI64::new(0);

pub fn gemini_ran_out() {
    let _ = GEMINI_RAN_OUT.compare_exchange(0, Utc::now().timestamp(), Ordering::SeqCst, Ordering::SeqCst);
}

/// Spend Kevin never logged: what his own sum says was still left when Google
/// said the credit was gone. Nothing when a top-up had just come in, because
/// Google can go on refusing calls for a few minutes after a payment.
fn unlogged_spend(balance_then: f64, just_topped_up: bool) -> Option<f64> {
    (!just_topped_up && balance_then >= 0.05).then_some(balance_then)
}

/// Google has no balance API, so running out is the one moment the real Gemini
/// balance is known: zero. The difference is recorded as spend, which brings
/// both consoles to zero and shows up in the daily report.
async fn record_unlogged_gemini(state: &AppState) {
    let secs = GEMINI_RAN_OUT.swap(0, Ordering::SeqCst);
    let Some(at) = DateTime::<Utc>::from_timestamp(secs, 0).filter(|_| secs > 0) else { return };
    let Some(p) = providers(&state.db).await.into_iter().find(|p| p.provider == "gemini") else { return };
    let (Some(start), Some(anchor)) = (p.anchor_balance, p.anchor_at) else { return };
    if at <= anchor {
        return;
    }
    let (Some(other_all), Some(other_after)) =
        (try_other_spend_since(state, "gemini", anchor).await, try_other_spend_since(state, "gemini", at).await)
    else {
        // Without the other environment's spend the difference would be too big.
        let _ = GEMINI_RAN_OUT.compare_exchange(0, secs, Ordering::SeqCst, Ordering::SeqCst);
        return;
    };
    let spent = local_spend_since(&state.db, "gemini", anchor).await - local_spend_since(&state.db, "gemini", at).await + other_all - other_after;
    let topped_up = topups_since(state, "gemini", anchor).await - topups_since(state, "gemini", at).await;
    let just_topped_up = topups_since(state, "gemini", at - chrono::Duration::minutes(30)).await > topups_since(state, "gemini", at).await;
    let Some(gap) = unlogged_spend(start + topped_up - spent, just_topped_up) else { return };
    tracing::warn!("spend console: ${gap:.2} of Gemini spend was never logged");
    if let Err(e) = sqlx::query(
        "INSERT INTO llm_usage (feature, provider, model, cost_usd, created_at) VALUES ('not_logged_by_kevin', 'gemini', 'unknown', $1::float8::numeric, $2)",
    )
    .bind(gap)
    .bind(at)
    .execute(&state.db)
    .await
    {
        tracing::error!("spend console: unlogged spend not saved: {e}");
    }
}

async fn gemini(state: &AppState, p: &Provider) -> Result<Reading, String> {
    let now = Utc::now();
    let month = pacific_month_start(now);
    let month_spend = local_spend_since(&state.db, "gemini", month).await + other_spend_since(state, "gemini", month).await;
    let balance = match (p.anchor_balance, p.anchor_at) {
        (Some(b), Some(at)) => {
            let spent = local_spend_since(&state.db, "gemini", at).await + other_spend_since(state, "gemini", at).await;
            Some(b + topups_since(state, "gemini", at).await - spent)
        }
        _ => None,
    };
    let resets = next_month_start(now - chrono::Duration::hours(8)) + chrono::Duration::hours(8);
    Ok(Reading { balance, month_spend: Some(month_spend), resets_at: Some(resets), ..Default::default() })
}

async fn monid(state: &AppState) -> Result<Reading, String> {
    let key = env("MONID_API_KEY").ok_or("MONID_API_KEY not set")?;
    let r = state
        .http_client
        .get("https://api.monid.ai/v1/wallet/balance")
        .bearer_auth(key)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = r.status();
    let d: Value = r.json().await.unwrap_or_default();
    let balance = d["balance"]["value"].as_f64().filter(|_| status.is_success()).ok_or(format!("Monid balance {status}"))?;
    Ok(Reading { balance: Some(balance), ..Default::default() })
}

async fn elevenlabs(state: &AppState) -> Result<Reading, String> {
    let key = env("ELEVENLABS_ADMIN_KEY").ok_or("ELEVENLABS_ADMIN_KEY not set")?;
    let r = state
        .http_client
        .get("https://api.elevenlabs.io/v1/user/subscription")
        .header("xi-api-key", key)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = r.status();
    let d: Value = r.json().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("ElevenLabs subscription {status}"));
    }
    let limit = d["character_limit"].as_f64().unwrap_or(0.0);
    let used = d["character_count"].as_f64().unwrap_or(0.0);
    Ok(Reading {
        balance: Some((limit - used).max(0.0)),
        total: Some(limit),
        month_spend: Some(used),
        resets_at: d["next_character_count_reset_unix"].as_i64().and_then(|t| Utc.timestamp_opt(t, 0).single()),
        plan: d["tier"].as_str().map(String::from),
    })
}

// ── Status and alerts ───────────────────────────────────────────────────────

pub fn label(provider: &str) -> &'static str {
    match provider {
        "claude" => "Claude",
        "gemini" => "Gemini",
        "monid" => "Monid",
        "elevenlabs" => "ElevenLabs",
        _ => "Provider",
    }
}

fn top_up_url(provider: &str) -> &'static str {
    match provider {
        "claude" => "https://platform.claude.com/settings/billing",
        "gemini" => "https://aistudio.google.com/billing",
        "monid" => "https://app.monid.ai/wallet",
        "elevenlabs" => "https://elevenlabs.io/app/subscription",
        _ => "",
    }
}

/// Dollars left before the nearer limit (credit or monthly cap); for
/// ElevenLabs the percent of characters left.
pub fn headroom(p: &Provider) -> Option<f64> {
    if p.provider == "elevenlabs" {
        return match (p.balance, p.total) {
            (Some(b), Some(t)) if t > 0.0 => Some(b / t * 100.0),
            _ => None,
        };
    }
    let cap_left = match (p.monthly_limit, p.month_spend) {
        (Some(l), Some(s)) => Some(l - s),
        _ => None,
    };
    match (p.balance, cap_left) {
        (Some(b), Some(c)) => Some(b.min(c)),
        (b, c) => b.or(c),
    }
}

fn fmt_amount(p: &Provider, v: f64) -> String {
    if p.provider == "elevenlabs" {
        format!("{v:.0}%")
    } else {
        format!("${v:.2}")
    }
}

/// Which provider month a limit warning belongs to, named after the month the
/// limit resets in. Google's month starts at 08:00 UTC, so the calendar month
/// would send the old month's warning again just after midnight UTC.
fn limit_month(resets_at: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    resets_at.unwrap_or_else(|| next_month_start(now)).format("%Y-%m").to_string()
}

async fn check_alerts(state: &AppState) {
    let send = alerts_enabled(state);
    let now = Utc::now();
    for p in providers(&state.db).await {
        let Some(left) = headroom(&p) else { continue };
        let low = left < p.warn_at;
        if !low {
            if p.low {
                let _ = sqlx::query("UPDATE spend_providers SET low = FALSE, low_alert_at = NULL WHERE provider = $1")
                    .bind(&p.provider)
                    .execute(&state.db)
                    .await;
            }
        } else {
            let due = p.low_alert_at.map_or(true, |t| now - t >= chrono::Duration::hours(REMIND_EVERY_HOURS));
            if due && send {
                low_email(state, &p, left, p.low).await;
            }
            if due || !p.low {
                let _ = sqlx::query("UPDATE spend_providers SET low = TRUE, low_alert_at = CASE WHEN $2 THEN now() ELSE low_alert_at END WHERE provider = $1")
                    .bind(&p.provider)
                    .bind(due && send)
                    .execute(&state.db)
                    .await;
            }
        }
        // Monthly cap 80% used: once per provider month.
        if let (Some(limit), Some(spent)) = (p.monthly_limit, p.month_spend) {
            let month = limit_month(p.resets_at, now);
            if limit > 0.0 && spent >= limit * LIMIT_ALERT_SHARE && p.limit_alert_month.as_deref() != Some(month.as_str()) && send {
                let subject = format!("{}: {:.0}% of the ${limit:.0} monthly limit used", label(&p.provider), spent / limit * 100.0);
                let html = format!(
                    "<p>{} has used <strong>${spent:.2}</strong> of its <strong>${limit:.0}</strong> monthly limit. At the limit it stops serving Kevin until the limit resets{}.</p><p><a href=\"{}\">Raise the limit</a> if you need more this month.</p>",
                    label(&p.provider),
                    p.resets_at.map(|t| format!(" on {}", t.format("%-d %b"))).unwrap_or_default(),
                    top_up_url(&p.provider),
                );
                email(state, &subject, &html).await;
                let _ = sqlx::query("UPDATE spend_providers SET limit_alert_month = $2 WHERE provider = $1")
                    .bind(&p.provider)
                    .bind(&month)
                    .execute(&state.db)
                    .await;
            }
        }
    }
}

async fn low_email(state: &AppState, p: &Provider, left: f64, reminder: bool) {
    let what = if p.provider == "elevenlabs" { "characters left this month" } else { "left" };
    let subject = format!(
        "{}{}: {} {what} (warning at {})",
        if reminder { "Reminder: " } else { "" },
        label(&p.provider),
        fmt_amount(p, left),
        fmt_amount(p, p.warn_at),
    );
    let basis = match p.provider.as_str() {
        "claude" | "gemini" => "Worked out from your last known balance, receipts since, and spend since.",
        _ => "Read from the provider.",
    };
    let html = format!(
        "<p>{} is down to <strong>{}</strong> {what}, under your warning limit of {}.</p><p><a href=\"{}\">Top up</a>. Once the receipt reaches Kevin the console updates by itself.</p><p style=\"color:#66656e;font-size:13px;\">{basis} You'll get a reminder every 24 hours until it's back above the limit.</p>",
        label(&p.provider),
        fmt_amount(p, left),
        fmt_amount(p, p.warn_at),
        top_up_url(&p.provider),
    );
    email(state, &subject, &html).await;
}

async fn email(state: &AppState, subject: &str, html: &str) {
    tracing::warn!("spend console alert: {subject}");
    crate::email::send_email(&state.http_client, state.resend_api_key.as_deref(), &state.email_from, ALERT_TO, subject, html).await;
}

// ── Receipts ────────────────────────────────────────────────────────────────

/// Words that mark a subscription or seat bill rather than prepaid API credit.
const SUBSCRIPTION_WORDS: &[&str] = &[
    "subscription", "claude pro", "claude max", "max plan", "pro plan", "team plan", "enterprise plan",
    "claude code", "claude.ai", "google workspace", "business starter", "business standard",
    "business plus", "per user", "seats",
];

fn subscription_word(subject: &str, body: &str) -> Option<&'static str> {
    let text = format!("{subject}\n{body}").to_lowercase();
    SUBSCRIPTION_WORDS.iter().copied().find(|w| text.contains(w))
}

pub fn is_receipts_copy(to: &str) -> bool {
    to.trim().to_ascii_lowercase().starts_with("receipts@")
}

const RECEIPT_SYSTEM: &str = "You read a forwarded billing email. Return JSON: {\"provider\": \"anthropic\" | \"google_gemini\" | \"other\", \"credit_purchase\": true if this confirms money paid for prepaid API credits (a receipt or payment confirmation), false for anything else (invoices for other products, usage reports, marketing, failed payments), \"amount\": the amount paid as a number or null, \"currency\": three-letter code or null}. Google Cloud / Google Payments emails about Gemini API prepayment count as google_gemini. Subscriptions are never a credit purchase: Claude Pro, Max or Team plans, Claude Code, Google Workspace.";

/// The payment reference in a Google receipt: "Your payment of $20.00
/// (reference CLOUD ZKw4QW on Mastercard ...) was applied".
fn payment_reference(body: &str) -> Option<String> {
    let text = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let start = text.to_ascii_lowercase().find("(reference ")? + "(reference ".len();
    let rest = &text[start..];
    let rest = &rest[..rest.find(')').unwrap_or(rest.len())];
    let reference = rest.split(" on ").next()?.trim();
    (4..=64).contains(&reference.len()).then(|| reference.to_string())
}

/// A receipt forwarded to receipts@mail.metatron.id.
pub async fn process_receipt(state: Arc<AppState>, from: &str, subject: &str, raw: &str) {
    let msg = mail_parser::MessageParser::default().parse(raw.as_bytes());
    let message_id = msg.as_ref().and_then(|m| m.message_id()).map(String::from);
    let subj = msg.as_ref().and_then(|m| m.subject()).map(String::from).unwrap_or_else(|| subject.to_string());
    let body = msg
        .as_ref()
        .and_then(|m| m.body_text(0).map(|t| t.to_string()))
        .unwrap_or_default();
    let sender = msg
        .as_ref()
        .and_then(|m| m.from())
        .and_then(|a| a.first())
        .and_then(|a| a.address())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| from.to_ascii_lowercase());

    // Gmail asks the new address to confirm the forwarding first.
    if sender.contains("forwarding-noreply@google.com") || subj.to_ascii_lowercase().contains("forwarding confirmation") {
        let code = body
            .split(|c: char| !c.is_ascii_digit())
            .find(|w| w.len() >= 8)
            .unwrap_or("")
            .to_string();
        let html = format!(
            "<p>Gmail wants to confirm forwarding to receipts@mail.metatron.id.</p><p>Confirmation code: <strong>{}</strong></p><p>Enter it in Gmail → Settings → Forwarding and POP/IMAP.</p>",
            if code.is_empty() { "(not found, see the message below)".to_string() } else { code },
        );
        email(&state, "Gmail forwarding code for Kevin's receipts", &format!("{html}<pre style=\"white-space:pre-wrap;font-size:12px;\">{}</pre>", html_escape(&body.chars().take(1500).collect::<String>()))).await;
        return;
    }

    // Subscriptions (Claude Pro/Max/Team, Claude Code, Google Workspace) come
    // from the same senders but aren't API credit: never counted, whatever
    // the AI says.
    if let Some(word) = subscription_word(&subj, &body) {
        tracing::info!("receipt: skipped, mentions \"{word}\" ({subj})");
        return;
    }

    let Some(key) = state.ai_api_key.as_deref() else { return };
    let prompt = format!("From: {sender}\nSubject: {subj}\n\n{}", body.chars().take(6000).collect::<String>());
    let (v, usage) = match crate::ai::complete_json_object(&state.http_client, "gemini", key, &state.gemini_model, RECEIPT_SYSTEM, &prompt).await {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("receipt: read failed: {e}");
            email(&state, "Kevin couldn't read a forwarded receipt", &format!("<p>Subject: {}</p><p>Error: {}</p><p>Check the balance in the console.</p>", html_escape(&subj), html_escape(&e))).await;
            return;
        }
    };
    crate::cost::record_llm_usage(&state.db, None, None, None, "spend_receipt", "gemini", &state.gemini_model, usage.input_tokens, usage.output_tokens).await;

    let provider = match v["provider"].as_str() {
        Some("anthropic") => "claude",
        Some("google_gemini") => "gemini",
        _ => "",
    };
    if provider.is_empty() || v["credit_purchase"].as_bool() != Some(true) {
        tracing::info!("receipt: not a credit purchase ({subj})");
        return;
    }
    let amount = v["amount"].as_f64().filter(|a| *a > 0.0);
    let currency = v["currency"].as_str().unwrap_or("").to_ascii_uppercase();
    let Some(amount) = amount.filter(|_| currency == "USD") else {
        email(
            &state,
            &format!("{}: receipt needs a look", label(provider)),
            &format!("<p>Kevin got a {} receipt but couldn't take the amount from it (amount {:?}, currency {currency}). The balance wasn't changed.</p><p>Subject: {}</p>", label(provider), v["amount"], html_escape(&subj)),
        )
        .await;
        return;
    };
    let reference = payment_reference(&body);
    if add_topup(&state, provider, amount, message_id.as_deref(), reference.as_deref(), &subj).await {
        relay_topup(&state, provider, amount, message_id.as_deref(), reference.as_deref(), &subj).await;
        let console = format!("{}/admin/spend", state.frontend_url.trim_end_matches('/'));
        email(
            &state,
            &format!("Added ${amount:.2} to {}", label(provider)),
            &format!(
                "<p>Kevin added <strong>${amount:.2}</strong> to the {} balance from your receipt \"{}\".</p><p>Wrong? <a href=\"{console}\">Remove it in the Spend Console</a>.</p>",
                label(provider),
                html_escape(&subj),
            ),
        )
        .await;
    }
}

/// Records a top-up once and re-checks the balances. The same email never
/// counts twice, nor does the same payment reference and amount within 3 days
/// (Google mails every billing contact).
pub async fn add_topup(state: &AppState, provider: &str, amount: f64, message_id: Option<&str>, reference: Option<&str>, subject: &str) -> bool {
    let inserted = match insert_topup(&state.db, provider, amount, message_id, reference, subject).await {
        Ok(new) => new,
        Err(e) => {
            tracing::error!("spend console: top-up not saved: {e}");
            false
        }
    };
    if inserted {
        tracing::info!("spend console: {provider} top-up ${amount:.2}");
        refresh(state).await;
    }
    inserted
}

async fn insert_topup(db: &sqlx::PgPool, provider: &str, amount: f64, message_id: Option<&str>, reference: Option<&str>, subject: &str) -> Result<bool, sqlx::Error> {
    let mut tx = db.begin().await?;
    // Copies arrive a second apart: one at a time, so the second sees the first.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('spend_topups'))").execute(&mut *tx).await?;
    let r = sqlx::query(
        "INSERT INTO spend_topups (provider, amount_usd, message_id, reference, subject)
         SELECT $1, $2::float8::numeric, $3, $4, $5
          WHERE NOT EXISTS (SELECT 1 FROM spend_topups
                             WHERE provider = $1 AND reference = $4 AND amount_usd = $2::float8::numeric
                               AND created_at > now() - INTERVAL '3 days')
         ON CONFLICT (message_id) DO NOTHING",
    )
    .bind(provider)
    .bind(amount)
    .bind(message_id)
    .bind(reference)
    .bind(subject)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(r.rows_affected() == 1)
}

#[derive(sqlx::FromRow, Serialize)]
pub struct Topup {
    pub id: uuid::Uuid,
    pub provider: String,
    pub amount_usd: f64,
    pub subject: Option<String>,
    pub created_at: DateTime<Utc>,
}

pub async fn recent_topups(db: &sqlx::PgPool) -> Vec<Topup> {
    sqlx::query_as::<_, Topup>(
        "SELECT id, provider, amount_usd::float8 AS amount_usd, subject, created_at FROM spend_topups ORDER BY created_at DESC LIMIT 20",
    )
    .fetch_all(db)
    .await
    .unwrap_or_default()
}

/// Removes a wrongly counted top-up here and in the other environment.
pub async fn remove_topup(state: &AppState, id: uuid::Uuid) -> bool {
    let message_id: Option<Option<String>> = sqlx::query_scalar("DELETE FROM spend_topups WHERE id = $1 RETURNING message_id")
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();
    let Some(message_id) = message_id else { return false };
    if let (Some(mid), Some(secret)) = (message_id.as_deref(), state.cron_secret.as_deref()) {
        let _ = state
            .http_client
            .post(format!("{}/cron/spend-topup-remove", other_backend(state)))
            .header("x-cron-secret", secret)
            .json(&json!({ "message_id": mid }))
            .timeout(Duration::from_secs(15))
            .send()
            .await;
    }
    refresh(state).await;
    true
}

/// A removal passed on by the other environment.
pub async fn remove_topup_by_message(state: &AppState, message_id: &str) {
    let r = sqlx::query("DELETE FROM spend_topups WHERE message_id = $1").bind(message_id).execute(&state.db).await;
    if matches!(r, Ok(ref d) if d.rows_affected() > 0) {
        refresh(state).await;
    }
}

/// Passes a top-up to the other environment, so both consoles agree.
async fn relay_topup(state: &AppState, provider: &str, amount: f64, message_id: Option<&str>, reference: Option<&str>, subject: &str) {
    let Some(secret) = state.cron_secret.as_deref() else { return };
    let _ = state
        .http_client
        .post(format!("{}/cron/spend-topup", other_backend(state)))
        .header("x-cron-secret", secret)
        .json(&json!({ "provider": provider, "amount": amount, "message_id": message_id, "reference": reference, "subject": subject }))
        .timeout(Duration::from_secs(15))
        .send()
        .await;
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    #[test]
    fn admin_key_reminder_days() {
        assert_eq!(super::admin_key_reminder_due(31), None);
        assert_eq!(super::admin_key_reminder_due(30), Some(30));
        assert_eq!(super::admin_key_reminder_due(8), Some(30));
        assert_eq!(super::admin_key_reminder_due(7), Some(7));
        assert_eq!(super::admin_key_reminder_due(1), Some(1));
        assert_eq!(super::admin_key_reminder_due(-3), Some(1));
    }

    use super::*;

    fn p(provider: &str, balance: Option<f64>, limit: Option<f64>, spent: Option<f64>, total: Option<f64>) -> Provider {
        Provider {
            provider: provider.into(),
            warn_at: 5.0,
            monthly_limit: limit,
            anchor_balance: None,
            anchor_at: None,
            balance,
            total,
            month_spend: spent,
            resets_at: None,
            plan: None,
            checked_at: None,
            last_error: None,
            low: false,
            low_alert_at: None,
            limit_alert_month: None,
        }
    }

    #[test]
    fn headroom_takes_the_nearer_limit() {
        assert_eq!(headroom(&p("claude", Some(19.0), Some(40.0), Some(3.0), None)), Some(19.0));
        assert_eq!(headroom(&p("gemini", Some(12.0), Some(20.0), Some(17.0), None)), Some(3.0));
        assert_eq!(headroom(&p("monid", Some(9.7), None, None, None)), Some(9.7));
        assert_eq!(headroom(&p("elevenlabs", Some(7311.0), None, None, Some(10000.0))).map(|v| v.round()), Some(73.0));
    }

    #[test]
    fn pacific_month() {
        let t = Utc.with_ymd_and_hms(2027, 1, 1, 5, 0, 0).unwrap();
        assert_eq!(pacific_month_start(t), Utc.with_ymd_and_hms(2026, 12, 1, 8, 0, 0).unwrap());
        assert!(is_receipts_copy("Receipts@mail.metatron.id"));
    }

    #[test]
    fn limit_warning_once_per_provider_month() {
        let at = |y, m, d, h| Utc.with_ymd_and_hms(y, m, d, h, 0, 0).unwrap();
        let december = Some(at(2027, 1, 1, 8));
        // 31 Dec and 1 Jan 00:00 UTC are still Google's December.
        assert_eq!(limit_month(december, at(2026, 12, 31, 8)), limit_month(december, at(2027, 1, 1, 0)));
        // After the reset a new warning may go out.
        assert_ne!(limit_month(december, at(2027, 1, 1, 7)), limit_month(Some(at(2027, 2, 1, 8)), at(2027, 1, 1, 9)));
        assert_eq!(limit_month(None, at(2026, 12, 31, 8)), "2027-01");
    }

    #[test]
    fn google_payment_reference() {
        let body = "Payment received Your payment of $20.00 (reference CLOUD\n ZKw4QW on Mastercard \u{2022}\u{2022}\u{2022}\u{2022} 2853) was applied";
        assert_eq!(payment_reference(body).as_deref(), Some("CLOUD ZKw4QW"));
        assert_eq!(payment_reference("Your receipt from Anthropic, PBC"), None);
    }

    #[test]
    fn unlogged_is_what_was_thought_to_be_left() {
        assert_eq!(unlogged_spend(9.55, false), Some(9.55));
        assert_eq!(unlogged_spend(9.55, true), None);
        assert_eq!(unlogged_spend(0.01, false), None);
        assert_eq!(unlogged_spend(-3.0, false), None);
    }

    #[test]
    fn subscriptions_never_count() {
        assert_eq!(subscription_word("Your receipt from Anthropic", "Claude Max plan, monthly"), Some("claude max"));
        assert!(subscription_word("Google Workspace: your invoice", "").is_some());
        assert_eq!(subscription_word("Your receipt from Anthropic, PBC", "Claude API prepaid credits $25.00"), None);
    }
}
