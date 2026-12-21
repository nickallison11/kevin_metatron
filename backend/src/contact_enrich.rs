//! Contact enrichment from a data provider (2026-12-21).
//!
//! A contact with a LinkedIn link or a website is looked up in Data Legion
//! (through Monid, $0.01 a match, misses free): the person for a /in/ link,
//! the company for a company page or a domain. Every answer is kept in
//! `contact_enrichment_raw` and reused for any account for `FRESH_DAYS`, so
//! nobody is paid for twice. Gemini then reads that record (no web search)
//! for sectors, stage and a one-liner; the web-search lookup is only the
//! fallback for contacts with nothing to look up by.

use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::monid::{self, For};
use crate::state::AppState;

const FRESH_DAYS: i32 = 180;
/// Google's charge per search the model runs (Gemini 3+ grounding, $14 per
/// 1,000 queries, 2026-12). Recorded so search lookups count in spend.
pub const SEARCH_QUERY_USD: f64 = 0.014;

/// What a contact can be looked up by, best first.
#[derive(Debug, PartialEq)]
pub enum Lookup {
    Person(String),
    CompanyPage(String),
    Domain(String),
}

impl Lookup {
    fn key(&self) -> String {
        match self {
            Lookup::Person(u) => format!("person:{u}"),
            Lookup::CompanyPage(u) => format!("company:{u}"),
            Lookup::Domain(d) => format!("domain:{d}"),
        }
    }
    fn endpoint(&self) -> &'static str {
        match self {
            Lookup::Person(_) => "/person/enrich/base/no-pii",
            _ => "/company/enrich/base",
        }
    }
    fn input(&self) -> Value {
        match self {
            Lookup::Person(u) | Lookup::CompanyPage(u) => json!({ "social_url": format!("https://www.{u}") }),
            Lookup::Domain(d) => json!({ "domain": d }),
        }
    }
}

/// "https://www.LinkedIn.com/in/jane-doe/?x=1" -> "linkedin.com/in/jane-doe".
fn clean_url(u: &str) -> String {
    let u = u.trim().to_lowercase();
    let u = u.split(['?', '#']).next().unwrap_or("");
    let u = u.trim_start_matches("https://").trim_start_matches("http://");
    let u = u.trim_start_matches("www.").trim_start_matches("m.");
    u.trim_end_matches('/').to_string()
}

/// "https://www.Example.com/ventures" -> "example.com".
fn domain(site: &str) -> Option<String> {
    let d = clean_url(site);
    let d = d.split('/').next().unwrap_or("").to_string();
    (d.contains('.') && !d.contains(' ') && !d.ends_with("linkedin.com")).then_some(d)
}

/// The best lookup for a contact: a person's LinkedIn, a company page, then
/// the website's domain.
pub fn pick(linkedin_url: Option<&str>, website: Option<&str>) -> Option<Lookup> {
    if let Some(l) = linkedin_url.map(clean_url).filter(|l| l.starts_with("linkedin.com/")) {
        let slug_ok = |p: &str| l.strip_prefix(p).is_some_and(|s| !s.is_empty());
        if slug_ok("linkedin.com/in/") {
            return Some(Lookup::Person(l));
        }
        if slug_ok("linkedin.com/company/") {
            return Some(Lookup::CompanyPage(l));
        }
    }
    website.and_then(domain).map(Lookup::Domain)
}

/// The first match for `lookup`, from the cache or a paid call. None when
/// nothing was found or the provider is unavailable (cap reached, no key).
pub async fn find(state: &AppState, lookup: &Lookup, who: For<'_>) -> Option<Value> {
    let key = lookup.key();
    let cached: Option<Value> = sqlx::query_scalar(
        "SELECT output FROM contact_enrichment_raw
          WHERE lookup_key = $1 AND created_at > NOW() - make_interval(days => $2)
          ORDER BY created_at DESC LIMIT 1",
    )
    .bind(&key)
    .bind(FRESH_DAYS)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();
    let output = match cached {
        Some(v) => v,
        None => {
            let out = match monid::run(state, "datalegion", lookup.endpoint(), lookup.input(), who).await {
                Ok(v) => v,
                Err(monid::Error::NotFound) => json!({ "matches": [] }),
                Err(_) => return None,
            };
            let _ = sqlx::query(
                "INSERT INTO contact_enrichment_raw (lookup_key, provider, endpoint, output, paid_by)
                 VALUES ($1, 'datalegion', $2, $3, $4)",
            )
            .bind(&key)
            .bind(lookup.endpoint())
            .bind(&out)
            .bind(who.user)
            .execute(&state.db)
            .await;
            out
        }
    };
    output["matches"].get(0).cloned().filter(|m| !m.is_null())
}

/// The match without ids, socials and other noise, as text for the model.
pub fn for_model(m: &Value) -> String {
    fn strip(v: &Value) -> Value {
        match v {
            Value::Object(o) => {
                let mut out = Map::new();
                for (k, v) in o {
                    if k.ends_with("_id") || k == "legion_id" || k == "socials" || k == "build_version" || k == "tickers" {
                        continue;
                    }
                    let v = match v {
                        // {"cleaned": "..."} -> "..."
                        Value::Object(inner) if inner.len() == 1 && inner.contains_key("cleaned") => inner["cleaned"].clone(),
                        other => strip(other),
                    };
                    if !v.is_null() {
                        out.insert(k.clone(), v);
                    }
                }
                Value::Object(out)
            }
            Value::Array(a) => Value::Array(a.iter().take(12).map(strip).collect()),
            other => other.clone(),
        }
    }
    let s = strip(m).to_string();
    s.chars().take(8000).collect()
}

/// A link or website the record gives directly (no model needed).
pub fn direct_links(m: &Value) -> (Option<String>, Option<String>) {
    let p = &m["person"];
    let c = &m["company"];
    let linkedin = p["linkedin_url"].as_str().or(c["linkedin_url"].as_str()).map(str::to_string);
    let site = c["domain"].as_str().or(p["company_domain"].as_str()).map(|d| format!("https://{d}"));
    (linkedin, site)
}

/// The plan name an account's costs are recorded under.
pub async fn plan_of(state: &AppState, user_id: Uuid) -> String {
    let (basic, pro): (bool, bool) = sqlx::query_as("SELECT is_basic, is_pro FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten()
        .unwrap_or((false, false));
    if pro { "pro" } else if basic { "basic" } else { "free" }.to_string()
}

/// Contacts an account may keep in its network.
pub fn contact_limit(plan: &str) -> i64 {
    match plan {
        "pro" => env_num("NETWORK_CONTACTS_PRO", 10_000),
        "basic" => env_num("NETWORK_CONTACTS_BASIC", 3_000),
        _ => env_num("NETWORK_CONTACTS_FREE", 50),
    }
}

/// Contacts an account may enrich each month (UTC) before using bought credits.
pub fn monthly_enrichments(plan: &str) -> i64 {
    match plan {
        "pro" => env_num("ENRICH_MONTHLY_PRO", 600),
        "basic" => env_num("ENRICH_MONTHLY_BASIC", 200),
        _ => env_num("ENRICH_MONTHLY_FREE", 50),
    }
}

fn env_num(name: &str, default: i64) -> i64 {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

/// Contacts enriched this month.
pub async fn used_this_month(db: &sqlx::PgPool, user_id: Uuid) -> i64 {
    sqlx::query_scalar::<_, i32>(
        "SELECT used FROM enrichment_usage WHERE user_id = $1 AND month = date_trunc('month', now() AT TIME ZONE 'UTC')::date",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
    .unwrap_or(0) as i64
}

/// Enrichments left now: this month's allowance, then bought credits.
pub fn left(plan: &str, used: i64, bought: i64) -> i64 {
    (monthly_enrichments(plan) - used).max(0) + bought.max(0)
}

/// Counts one enrichment; true when it came out of bought credits.
pub async fn count_one(db: &sqlx::PgPool, user_id: Uuid, plan: &str) -> bool {
    let used: i32 = sqlx::query_scalar(
        "INSERT INTO enrichment_usage (user_id, month, used) VALUES ($1, date_trunc('month', now() AT TIME ZONE 'UTC')::date, 1)
         ON CONFLICT (user_id, month) DO UPDATE SET used = enrichment_usage.used + 1
         RETURNING used",
    )
    .bind(user_id)
    .fetch_one(db)
    .await
    .unwrap_or(0);
    used as i64 > monthly_enrichments(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_person_then_company_then_domain() {
        assert_eq!(
            pick(Some("https://www.LinkedIn.com/in/Jane-Doe/?trk=x"), Some("acme.com")),
            Some(Lookup::Person("linkedin.com/in/jane-doe".into()))
        );
        assert_eq!(
            pick(Some("http://linkedin.com/company/acme-vc/"), None),
            Some(Lookup::CompanyPage("linkedin.com/company/acme-vc".into()))
        );
        assert_eq!(pick(Some("https://linkedin.com/in/"), Some("https://www.Acme.vc/team")), Some(Lookup::Domain("acme.vc".into())));
        assert_eq!(pick(None, Some("not a site")), None);
        assert_eq!(pick(None, Some("https://www.linkedin.com/company/x")), None);
    }

    #[test]
    fn model_text_drops_ids_and_unwraps_cleaned() {
        let m = json!({"person": {"legion_id": "x", "full_name": "jane", "headline": {"cleaned": "partner at acme"}, "company_linkedin_id": "1", "socials": []}});
        let t = for_model(&m);
        assert!(t.contains("partner at acme") && t.contains("jane"));
        assert!(!t.contains("legion_id") && !t.contains("socials") && !t.contains("company_linkedin_id"));
    }

    #[test]
    fn allowance_then_bought_credits() {
        assert_eq!(left("basic", 0, 0), 200);
        assert_eq!(left("basic", 150, 10), 60);
        assert_eq!(left("basic", 250, 10), 10);
        assert_eq!(left("free", 50, 0), 0);
        assert_eq!(contact_limit("pro"), 10_000);
        assert_eq!(contact_limit("anything"), 50);
    }

    #[test]
    fn links_come_from_the_record() {
        let m = json!({"company": {"domain": "acme.vc", "linkedin_url": "https://www.linkedin.com/company/acme"}});
        assert_eq!(direct_links(&m), (Some("https://www.linkedin.com/company/acme".into()), Some("https://acme.vc".into())));
    }
}
