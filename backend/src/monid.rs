//! Monid (monid.ai, 2026-12-15): one API for LinkedIn profiles, company data
//! and recently funded startups. It replaced Coresignal and Bright Data.
//!
//! - Profiles: Monid's own free tool (`sft`), 30 a day for the whole
//!   platform. Free accounts may use at most `FREE_SLOTS` of them; paid
//!   accounts fall back to Data Legion ($0.01) when they are gone.
//! - Companies: Data Legion ($0.01).
//! - Startups outside metatron: Fundable ($0.06 a company) + Hunter's
//!   company addresses ($0.0245 a domain).
//!
//! Every call is recorded in `llm_usage` (provider "monid", model
//! "<provider><endpoint>"), and paid calls stop for the month once they add
//! up to `MONID_MONTHLY_LIMIT_USD` (default $20).

use std::time::Duration;

use serde_json::{json, Value};
use uuid::Uuid;

use crate::state::AppState;

const API: &str = "https://api.monid.ai/v1/run";
const RUNS: &str = "https://api.monid.ai/v1/runs";
/// Some endpoints (Hunter's email check) reply "RUNNING": the result is
/// fetched by run id, every `POLL` for up to `POLL_FOR`.
const POLL: Duration = Duration::from_secs(3);
const POLL_FOR: Duration = Duration::from_secs(90);
/// Free profile lookups a day (Monid's limit for `/free/linkedin/enrich`).
const SFT_DAILY: i64 = 30;
/// Of those, at most this many for Free accounts, so paid sign-ups keep room.
const FREE_SLOTS: i64 = 20;
const MONTHLY_DEFAULT_USD: f64 = 20.0;
pub const FREE_PROFILE: (&str, &str) = ("sft", "/free/linkedin/enrich");

#[derive(Debug, PartialEq)]
pub enum Error {
    /// No key, the monthly cap is reached, or Monid's own limit (429).
    Unavailable,
    /// Nothing found (404, or no match).
    NotFound,
    Failed(String),
}

fn key() -> Option<String> {
    crate::linkedin::env_key("MONID_API_KEY")
}

/// Who the call is for, for the usage table.
#[derive(Clone, Copy, Default)]
pub struct For<'a> {
    /// The paying user whose plan pays for the call: their monthly AI budget
    /// (ai_budget.rs) counts it. None for platform costs (profiles).
    pub user: Option<Uuid>,
    pub role: Option<&'a str>,
    /// "free", "basic" or "pro"; None for platform jobs.
    pub tier: Option<&'a str>,
    pub feature: &'a str,
}

fn model(provider: &str, endpoint: &str) -> String {
    format!("{provider}{endpoint}")
}

/// True while this month's (UTC) paid Monid calls are under the cap.
async fn under_cap(state: &AppState) -> bool {
    let cap = crate::linkedin::env_key("MONID_MONTHLY_LIMIT_USD")
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(MONTHLY_DEFAULT_USD);
    let spent: f64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(cost_usd), 0)::float8 FROM llm_usage
          WHERE provider = 'monid' AND created_at >= date_trunc('month', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'",
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(f64::MAX);
    spent < cap
}

/// Whether a free profile lookup is left today (UTC) for this account.
pub async fn free_profile_left(state: &AppState, free_account: bool) -> bool {
    let (total, free): (i64, i64) = sqlx::query_as(
        "SELECT COUNT(*), COUNT(*) FILTER (WHERE subscription_tier = 'free') FROM llm_usage
          WHERE provider = 'monid' AND model = $1
            AND created_at >= date_trunc('day', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'",
    )
    .bind(model(FREE_PROFILE.0, FREE_PROFILE.1))
    .fetch_one(&state.db)
    .await
    .unwrap_or((i64::MAX, i64::MAX));
    slots_left(total, free, free_account)
}

fn slots_left(total: i64, free: i64, free_account: bool) -> bool {
    total < SFT_DAILY && (!free_account || free < FREE_SLOTS)
}

/// Runs one endpoint and returns its `output`. `input` is the endpoint's
/// body, or `{"queryParams": {...}}` for GET-style endpoints.
pub async fn run(state: &AppState, provider: &str, endpoint: &str, input: Value, who: For<'_>) -> Result<Value, Error> {
    let key = key().ok_or(Error::Unavailable)?;
    if provider != "sft" && !under_cap(state).await {
        tracing::info!("monid {provider}{endpoint}: monthly cap reached");
        return Err(Error::Unavailable);
    }
    let resp = state
        .http_client
        .post(API)
        .bearer_auth(&key)
        .json(&json!({ "provider": provider, "endpoint": endpoint, "input": input }))
        .timeout(Duration::from_secs(120))
        .send()
        .await
        .map_err(|e| Error::Failed(e.to_string()))?;
    let status = resp.status();
    let mut d: Value = resp.json().await.unwrap_or_default();
    if status.is_success() && unfinished(&d) {
        d = wait(state, &key, &d).await;
    }
    if status.as_u16() == 429 {
        tracing::info!("monid {provider}{endpoint}: limit reached");
        return Err(Error::Unavailable);
    }
    if status.as_u16() == 404 || d["providerResponse"]["httpStatus"].as_u64() == Some(404) {
        return Err(Error::NotFound);
    }
    if !status.is_success() || d["status"].as_str() != Some("COMPLETED") {
        let msg = d["message"].as_str().or(d["status"].as_str()).unwrap_or("no reply").to_string();
        tracing::info!("monid {provider}{endpoint}: {status} {msg}");
        return Err(Error::Failed(msg));
    }
    crate::cost::record_cost(&state.db, who.user, who.role, who.tier, who.feature, "monid", &model(provider, endpoint), cost_usd(&d))
        .await;
    Ok(d["output"].clone())
}

fn unfinished(d: &Value) -> bool {
    matches!(d["status"].as_str(), Some("RUNNING") | Some("PENDING") | Some("QUEUED") | Some("STARTED"))
}

/// Fetches a "RUNNING" run until it ends (or `POLL_FOR` passes).
async fn wait(state: &AppState, key: &str, first: &Value) -> Value {
    let Some(id) = first["runId"].as_str() else { return first.clone() };
    let started = std::time::Instant::now();
    let mut last = first.clone();
    while started.elapsed() < POLL_FOR {
        tokio::time::sleep(POLL).await;
        let Ok(r) = state.http_client.get(format!("{RUNS}/{id}")).bearer_auth(key).timeout(Duration::from_secs(30)).send().await
        else {
            continue;
        };
        let Ok(v) = r.json::<Value>().await else { continue };
        last = v;
        if !unfinished(&last) {
            break;
        }
    }
    last
}

/// The call's price in dollars: the first reply reports micro-dollars
/// (`billing.reportedCost`), a fetched run reports dollars (`cost`).
fn cost_usd(d: &Value) -> f64 {
    let c = &d["billing"]["reportedCost"];
    if let Some(v) = c["value"].as_f64() {
        return match c["unit"].as_str() {
            Some("MICRO_DOLLAR") => v / 1_000_000.0,
            _ => v,
        };
    }
    d["cost"]["value"].as_f64().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_slots() {
        assert!(slots_left(0, 0, true));
        assert!(!slots_left(20, 20, true));
        assert!(slots_left(20, 20, false));
        assert!(!slots_left(30, 5, false));
    }

    #[test]
    fn micro_dollars() {
        let d = json!({"billing": {"reportedCost": {"currency": "USD", "value": 24500, "unit": "MICRO_DOLLAR"}}});
        assert!((cost_usd(&d) - 0.0245).abs() < 1e-9);
        assert_eq!(cost_usd(&json!({})), 0.0);
        assert!((cost_usd(&json!({"cost": {"value": 0.01225, "currency": "USD"}})) - 0.01225).abs() < 1e-9);
        assert!(unfinished(&json!({"status": "RUNNING"})));
        assert!(!unfinished(&json!({"status": "COMPLETED"})));
    }
}
