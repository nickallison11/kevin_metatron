//! Startups outside metatron that Kevin finds for investors (2026-12-14).
//!
//! When a paid investor's matches refresh, Kevin searches Coresignal for
//! startups that fit their sectors and stages, have raised recently and list
//! a public company email. A few new ones are fetched per run (20 credits
//! each) and saved as `connector_network_contacts` (role 'founder') under the
//! metatron connector account, so matching and intros treat them like the
//! imported investors. Only company addresses (hello@, info@ …) are kept,
//! never a named person's email.

use std::time::Duration;

use chrono::{Datelike, Utc};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::linkedin::{coresignal_get, env_key, CORESIGNAL, USER_AGENT};
use crate::state::AppState;

/// New startups fetched per match refresh.
const PER_RUN: usize = 3;
/// New startups fetched per month across everyone (OUTSIDE_FOUNDERS_MONTHLY_LIMIT).
const MONTHLY_DEFAULT: i64 = 20;

/// Company addresses only: the start of the address before the @.
const ROLE_ADDRESSES: &[&str] = &[
    "hello", "hi", "info", "contact", "team", "founders", "office", "general", "inquiries", "enquiries", "invest",
    "investors", "ir", "partnerships", "hey",
];

/// The account that holds metatron's own list (imported investors, and the
/// startups found here): a connector with a metatron address.
pub async fn metatron_connector(state: &AppState) -> Option<Uuid> {
    sqlx::query_scalar(
        r#"SELECT u.id FROM users u
            WHERE u.role::text = 'INTERMEDIARY'
              AND (LOWER(u.email) LIKE '%@metatron.id' OR LOWER(u.email) LIKE '%@metatrondao.io')
            ORDER BY (SELECT COUNT(*) FROM connector_network_contacts c WHERE c.connector_user_id = u.id) DESC
            LIMIT 1"#,
    )
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten()
}

/// Whether an email belongs to metatron's own connector account.
pub fn is_metatron_address(email: &str) -> bool {
    let e = email.trim().to_lowercase();
    e.ends_with("@metatron.id") || e.ends_with("@metatrondao.io")
}

/// The round names Coresignal uses for an investor's stages.
fn rounds(stages: &[String]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = vec![];
    for s in stages {
        let r = match s.trim().to_lowercase().as_str() {
            "idea" | "pre-seed" | "seed" => "Seed",
            "series-a" => "Series A",
            "series-b" => "Series B",
            "series-c" => "Series C",
            "growth" => "Series D",
            _ => continue,
        };
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

/// A company address from the list, never a person's.
fn company_address(emails: &[String]) -> Option<String> {
    emails.iter().map(|e| e.trim().to_lowercase()).find(|e| {
        let Some((local, domain)) = e.split_once('@') else { return false };
        domain.contains('.') && ROLE_ADDRESSES.contains(&local)
    })
}

/// LinkedIn industries of service businesses, not startups.
const SERVICE_INDUSTRIES: &[&str] = &[
    "IT Services and IT Consulting",
    "Business Consulting and Services",
    "Management Consulting",
    "Outsourcing and Offshoring Consulting",
    "Staffing and Recruiting",
    "Advertising Services",
    "Marketing Services",
    "Accounting",
    "Legal Services",
    "Design Services",
];
/// Startups only: founded in the last this many years, at most this many staff.
const MAX_AGE_YEARS: i32 = 8;
const MAX_STAFF: i64 = 200;

fn search_body(sector: &str, rounds: &[&str], countries: &[String]) -> Value {
    let year = Utc::now().year();
    let since = Utc::now().date_naive().with_year(year - 2).unwrap_or_default();
    let mut must = vec![
        // What the company is (industry, categories), not any mention in
        // its description.
        json!({"multi_match": {"query": sector, "fields": ["industry", "categories_and_keywords"]}}),
        json!({"range": {"last_funding_round.announced_date": {"gte": since.to_string()}}}),
        json!({"range": {"founded_year": {"gte": year - MAX_AGE_YEARS}}}),
        json!({"range": {"employees_count": {"lte": MAX_STAFF}}}),
        json!({"exists": {"field": "company_emails"}}),
    ];
    if !rounds.is_empty() {
        let should: Vec<Value> = rounds.iter().map(|r| json!({"match_phrase": {"last_funding_round.type": r}})).collect();
        must.push(json!({"bool": {"should": should, "minimum_should_match": 1}}));
    }
    if !countries.is_empty() {
        // A country ("Kenya") or a region ("Africa").
        let should: Vec<Value> = countries
            .iter()
            .flat_map(|c| [json!({"match_phrase": {"hq_country": c}}), json!({"match_phrase": {"hq_region": c}})])
            .collect();
        must.push(json!({"bool": {"should": should, "minimum_should_match": 1}}));
    }
    let must_not: Vec<Value> = SERVICE_INDUSTRIES.iter().map(|i| json!({"match_phrase": {"industry": i}})).collect();
    json!({"query": {"bool": {"must": must, "must_not": must_not}}})
}

/// Whole sentences up to `max` characters; a single long first sentence is
/// cut at a word, with "…".
pub(crate) fn short_description(s: &str, max: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= max {
        return s;
    }
    let head: String = s.chars().take(max).collect();
    if let Some(i) = head.rfind(|c| c == '.' || c == '!' || c == '?') {
        if i > max / 3 {
            return head[..=i].to_string();
        }
    }
    let cut = head.rfind(' ').unwrap_or(head.len());
    format!("{}…", head[..cut].trim_end_matches(|c: char| c == ',' || c == ';' || c == ':'))
}

async fn search(state: &AppState, key: &str, body: &Value) -> Vec<i64> {
    let Ok(resp) = state
        .http_client
        .post(format!("{CORESIGNAL}/company_multi_source/search/es_dsl"))
        .header("apikey", key)
        .header("user-agent", USER_AGENT)
        .json(body)
        .timeout(Duration::from_secs(30))
        .send()
        .await
    else {
        return vec![];
    };
    if !resp.status().is_success() {
        tracing::info!("outside founders search: {}", resp.status());
        return vec![];
    }
    resp.json().await.unwrap_or_default()
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// Finds and saves a few new startups for this investor. Quiet on any
/// failure: matching goes on with what is already saved.
pub async fn discover(state: &AppState, investor_id: Uuid) {
    let Some(key) = env_key("CORESIGNAL_API_KEY") else { return };
    let limit = env_key("OUTSIDE_FOUNDERS_MONTHLY_LIMIT")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(MONTHLY_DEFAULT);
    let used: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM connector_network_contacts WHERE coresignal_id IS NOT NULL AND created_at >= date_trunc('month', NOW())",
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(i64::MAX);
    if used >= limit {
        return;
    }
    let Some(owner) = metatron_connector(state).await else { return };

    let profile: Option<(Option<Vec<String>>, Option<Vec<String>>, Option<Vec<String>>)> =
        sqlx::query_as("SELECT sectors, stages, geographies FROM investor_profiles WHERE user_id = $1")
            .bind(investor_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();
    let Some((sectors, stages, geographies)) = profile else { return };
    let sectors: Vec<String> = sectors
        .unwrap_or_default()
        .into_iter()
        .filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("other"))
        .take(3)
        .collect();
    if sectors.is_empty() {
        return;
    }
    let rounds = rounds(&stages.unwrap_or_default());
    let countries: Vec<String> = geographies.unwrap_or_default().into_iter().filter(|g| !g.trim().is_empty()).collect();

    let mut room = (limit - used).min(PER_RUN as i64) as usize;
    for sector in &sectors {
        if room == 0 {
            break;
        }
        // Their countries first; anywhere when nothing is found there.
        let mut ids = search(state, &key, &search_body(sector, &rounds, &countries)).await;
        if ids.is_empty() && !countries.is_empty() {
            ids = search(state, &key, &search_body(sector, &rounds, &[])).await;
        }
        ids.truncate(200);
        let known: Vec<i64> = sqlx::query_scalar("SELECT coresignal_id FROM connector_network_contacts WHERE coresignal_id = ANY($1)")
            .bind(&ids)
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();
        for id in ids.into_iter().filter(|i| !known.contains(i)) {
            if room == 0 {
                break;
            }
            let Some(d) = coresignal_get(state, &key, &format!("/company_multi_source/collect/{id}")).await else { continue };
            room -= 1;
            save(state, owner, id, &d).await;
        }
    }
}

/// Saves one company. One without a company address is kept archived, so
/// it is never fetched (and paid for) again.
async fn save(state: &AppState, owner: Uuid, id: i64, d: &Value) {
    let emails: Vec<String> = d["company_emails"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let email = company_address(&emails);
    let suppressed = match &email {
        Some(e) => crate::routes::unsubscribe::is_suppressed(&state.db, e).await,
        None => false,
    };
    let name = text(&d["company_name"]).unwrap_or_else(|| "Startup".into());
    let description = text(&d["description"]).map(|s| short_description(&s, 300));
    let round = text(&d["last_funding_round"]["type"]);
    let r = sqlx::query(
        r#"INSERT INTO connector_network_contacts
              (connector_user_id, role, name, email, firm_or_company, linkedin_url, website,
               one_liner, sector_focus, stage_focus, geography, notes, is_archived, coresignal_id)
           VALUES ($1, 'founder', $2, $3, $2, $4, $5, $6, $7, $8, $9, 'Found by Kevin on Coresignal', $10, $11)
           ON CONFLICT DO NOTHING"#,
    )
    .bind(owner)
    .bind(&name)
    .bind(&email)
    .bind(text(&d["linkedin_url"]))
    .bind(text(&d["website"]))
    .bind(&description)
    .bind(text(&d["industry"]))
    .bind(&round)
    .bind(text(&d["hq_country"]))
    .bind(email.is_none() || suppressed)
    .bind(id)
    .execute(&state.db)
    .await;
    if let Err(e) = r {
        tracing::warn!("outside founder save {id}: {e}");
    } else {
        tracing::info!("outside founder {id} {name}: {}", if email.is_some() { "saved" } else { "no company address, archived" });
    }
}

#[cfg(test)]
mod tests {
    use super::{company_address, is_metatron_address, rounds, search_body, short_description};

    #[test]
    fn picks_company_addresses_only() {
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(company_address(&v(&["jane.doe@spare.com", "Hello@Spare.com"])).as_deref(), Some("hello@spare.com"));
        assert_eq!(company_address(&v(&["jane@spare.com"])), None);
        assert_eq!(company_address(&v(&["info@localhost"])), None);
    }

    #[test]
    fn maps_stages() {
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(rounds(&v(&["pre-seed", "seed", "series-a"])), vec!["Seed", "Series A"]);
        assert!(rounds(&v(&["profitable"])).is_empty());
    }

    #[test]
    fn descriptions_end_cleanly() {
        assert_eq!(short_description("Short one.", 300), "Short one.");
        let long = format!("{} Second sentence that runs on and on.", "First sentence here.".repeat(1));
        assert_eq!(short_description(&long, 30), "First sentence here.");
        assert_eq!(short_description("one two three four five six", 15), "one two three…");
    }

    #[test]
    fn search_leaves_out_services() {
        let b = search_body("Fintech", &["Seed"], &[]).to_string();
        assert!(b.contains("IT Services and IT Consulting"));
        assert!(b.contains("founded_year") && b.contains("employees_count"));
        assert!(!b.contains("\"description\""));
    }

    #[test]
    fn metatron_addresses() {
        assert!(is_metatron_address("connector@metatron.id"));
        assert!(is_metatron_address("Nick@MetatronDAO.io"));
        assert!(!is_metatron_address("someone@gmail.com"));
    }
}
