//! Startups outside metatron that Kevin finds for investors (2026-12-14;
//! via Monid since 2026-12-15).
//!
//! When a paid investor's matches refresh, Kevin searches Fundable for
//! startups in their sectors, countries and stages that raised recently,
//! newest rounds first ($0.06 a company), then asks Hunter for each one's
//! company addresses ($0.0245). A few new ones are saved per run as
//! `connector_network_contacts` (role 'founder') under the metatron connector
//! account, so matching and intros treat them like the imported investors.
//! Only company addresses (hello@, info@ …) are kept, never a named person's
//! email.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use chrono::{Datelike, Utc};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::linkedin::env_key;
use crate::monid::{self, For};
use crate::state::AppState;

/// New startups saved per match refresh.
const PER_RUN: usize = 3;
/// New startups saved per month across everyone (OUTSIDE_FOUNDERS_MONTHLY_LIMIT).
const MONTHLY_DEFAULT: i64 = 20;
/// Result pages tried per search when the first ones hold only known startups.
const MAX_PAGES: i64 = 3;
/// Startups only: founded in the last this many years, at most 250 staff.
const MAX_AGE_YEARS: i32 = 8;
const STAFF: &[&str] = &["1-10", "11-50", "51-100", "101-250"];
const WHO: For<'static> = For { role: None, tier: None, feature: "outside_founders" };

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

/// Fundable's round types for an investor's stages ("pre" = Pre-Seed).
fn rounds(stages: &[String]) -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    for s in stages {
        let r = match s.trim().to_lowercase().as_str() {
            "idea" | "pre-seed" => json!({"type": "SEED", "pre": true}),
            "seed" => json!({"type": "SEED"}),
            "series-a" => json!({"type": "SERIES_A"}),
            "series-b" => json!({"type": "SERIES_B"}),
            "series-c" => json!({"type": "SERIES_C"}),
            "growth" => json!({"type": "SERIES_D"}),
            _ => continue,
        };
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

/// "Seed", "Pre-Seed", "Series A", "Pre-Series A" from Fundable's latest round.
fn round_label(deal: &Value) -> Option<String> {
    let t = deal["type"].as_str()?;
    let base = match t {
        "SEED" => "Seed".to_string(),
        _ if t.starts_with("SERIES_") => format!("Series {}", &t[7..]),
        _ => return None,
    };
    Some(if deal["pre"].as_bool().unwrap_or(false) { format!("Pre-{base}") } else { base })
}

/// A company address from the list, never a person's.
fn company_address(emails: &[String]) -> Option<String> {
    emails.iter().map(|e| e.trim().to_lowercase()).find(|e| {
        let Some((local, domain)) = e.split_once('@') else { return false };
        domain.contains('.') && ROLE_ADDRESSES.contains(&local)
    })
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

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// Fundable's code for a sector or place name, looked up once (free).
/// Sectors: `("super_categories" | "industries", permalink)`;
/// places: `("locations", permalink)`.
async fn code(state: &AppState, kind: &str, name: &str) -> Option<(&'static str, String)> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<(&'static str, String)>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let k = format!("{kind}:{}", name.trim().to_lowercase());
    if let Some(v) = cache.lock().ok().and_then(|c| c.get(&k).cloned()) {
        return v;
    }
    let endpoint = if kind == "sector" { "/industry/search" } else { "/location/search" };
    let out = monid::run(state, "fundable", endpoint, json!({"queryParams": {"name": name.trim()}}), WHO).await.ok()?;
    let found = pick_code(kind, name, &out);
    if found.is_none() {
        tracing::info!("outside founders: no Fundable {kind} for {name}");
    }
    if let Ok(mut c) = cache.lock() {
        c.insert(k, found.clone());
    }
    found
}

/// The best match from a Fundable industry or location search: the same
/// name first (a super-category over an industry: it covers related ones),
/// else the first result.
fn pick_code(kind: &str, name: &str, out: &Value) -> Option<(&'static str, String)> {
    let key = if kind == "sector" { "industries" } else { "locations" };
    // Fundable replies `{"success": true, "data": {...}}`.
    let rows = out["data"][key].as_array().or_else(|| out[key].as_array())?;
    let same = |r: &&Value| r["name"].as_str().is_some_and(|n| {
        let n = n.to_lowercase();
        let want = name.trim().to_lowercase();
        n == want || n.starts_with(&format!("{want} ("))
    });
    let row = rows
        .iter()
        .filter(same)
        .max_by_key(|r| r["industry_type"].as_str() == Some("SUPER_CATEGORY"))
        .or_else(|| rows.first())?;
    let permalink = text(&row["permalink"])?;
    let field = match (kind, row["industry_type"].as_str()) {
        ("sector", Some("SUPER_CATEGORY")) => "super_categories",
        ("sector", _) => "industries",
        _ => "locations",
    };
    Some((field, permalink))
}

fn search_body(sector: &(&str, String), places: &[String], types: &[Value], page: i64, size: usize) -> Value {
    let since = Utc::now().date_naive().with_year(Utc::now().year() - 2).unwrap_or_default();
    let mut company = json!({ "employee_count": STAFF, "ipo_status": ["private"] });
    company[sector.0] = json!([sector.1]);
    if !places.is_empty() {
        company["locations"] = json!(places);
    }
    let mut deal = json!({ "date_start": since.to_string() });
    if !types.is_empty() {
        deal["financing_types"] = json!(types);
    }
    json!({ "company": company, "latest_deal": deal, "sort_by": "most_recent_raise", "page": page, "page_size": size })
}

/// Startups founded too long ago are left out (Fundable has no filter for it).
fn young_enough(c: &Value) -> bool {
    let year = c["founded_date"].as_str().and_then(|d| d.get(..4)).and_then(|y| y.parse::<i32>().ok());
    year.map_or(true, |y| y >= Utc::now().year() - MAX_AGE_YEARS)
}

/// Finds and saves a few new startups for this investor. Quiet on any
/// failure: matching goes on with what is already saved.
pub async fn discover(state: &AppState, investor_id: Uuid) {
    if env_key("MONID_API_KEY").is_none() {
        return;
    }
    let limit = env_key("OUTSIDE_FOUNDERS_MONTHLY_LIMIT")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(MONTHLY_DEFAULT);
    let used: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM connector_network_contacts
          WHERE (coresignal_id IS NOT NULL OR fundable_id IS NOT NULL) AND created_at >= date_trunc('month', NOW())",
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
    let types = rounds(&stages.unwrap_or_default());
    let mut places = vec![];
    for g in geographies.unwrap_or_default().iter().filter(|g| !g.trim().is_empty()) {
        if let Some((_, p)) = code(state, "place", g).await {
            places.push(p);
        }
    }

    let mut room = (limit - used).min(PER_RUN as i64) as usize;
    for sector in &sectors {
        if room == 0 {
            break;
        }
        let Some(sector) = code(state, "sector", sector).await else { continue };
        // Their countries first; anywhere when nothing is found there.
        let tries: Vec<&[String]> = if places.is_empty() { vec![&[]] } else { vec![&places, &[]] };
        let mut saved_any = false;
        'places: for p in tries {
            for page in 0..MAX_PAGES {
                let Ok(out) =
                    monid::run(state, "fundable", "/companies", search_body(&sector, p, &types, page, PER_RUN), WHO).await
                else {
                    break 'places;
                };
                let found: Vec<Value> = out["data"]["companies"].as_array().cloned().unwrap_or_default();
                let ids: Vec<Uuid> = found.iter().filter_map(|c| c["id"].as_str()?.parse().ok()).collect();
                let known: HashSet<Uuid> =
                    sqlx::query_scalar("SELECT fundable_id FROM connector_network_contacts WHERE fundable_id = ANY($1)")
                        .bind(&ids)
                        .fetch_all(&state.db)
                        .await
                        .unwrap_or_default()
                        .into_iter()
                        .collect();
                for c in &found {
                    let Some(id) = c["id"].as_str().and_then(|i| i.parse::<Uuid>().ok()) else { continue };
                    if room == 0 || known.contains(&id) || !young_enough(c) {
                        continue;
                    }
                    save(state, owner, id, c).await;
                    room -= 1;
                    saved_any = true;
                }
                if room == 0 {
                    break 'places;
                }
                // The last page: no more results here.
                if found.len() < PER_RUN {
                    break;
                }
            }
            if saved_any {
                break;
            }
        }
    }
}

/// The company's own addresses from Hunter (generic ones only).
async fn company_emails(state: &AppState, domain: &str) -> Vec<String> {
    let input = json!({ "domain": domain, "type": "generic", "limit": 10 });
    let Ok(out) = monid::run(state, "hunterio", "/domain-search", input, WHO).await else { return vec![] };
    out["data"]["emails"]
        .as_array()
        .map(|a| a.iter().filter_map(|e| text(&e["value"])).collect())
        .unwrap_or_default()
}

/// Saves one company. One without a company address is kept archived, so
/// it is never paid for again.
async fn save(state: &AppState, owner: Uuid, id: Uuid, c: &Value) {
    let domain = text(&c["domain"]);
    let emails = match &domain {
        Some(d) => company_emails(state, d).await,
        None => vec![],
    };
    let email = company_address(&emails);
    let suppressed = match &email {
        Some(e) => crate::routes::unsubscribe::is_suppressed(&state.db, e).await,
        None => false,
    };
    let name = text(&c["name"]).unwrap_or_else(|| "Startup".into());
    let description = text(&c["short_description"])
        .or_else(|| text(&c["long_description"]))
        .map(|s| short_description(&s, 300));
    let industries: Vec<String> = c["industries"]
        .as_array()
        .map(|a| a.iter().filter_map(|i| text(&i["name"])).take(3).collect())
        .unwrap_or_default();
    let r = sqlx::query(
        r#"INSERT INTO connector_network_contacts
              (connector_user_id, role, name, email, firm_or_company, linkedin_url, website,
               one_liner, sector_focus, stage_focus, geography, notes, is_archived, fundable_id)
           VALUES ($1, 'founder', $2, $3, $2, $4, $5, $6, $7, $8, $9, 'Found by Kevin', $10, $11)
           ON CONFLICT DO NOTHING"#,
    )
    .bind(owner)
    .bind(&name)
    .bind(&email)
    .bind(text(&c["linkedin"]))
    .bind(domain.as_ref().map(|d| format!("https://{d}")))
    .bind(&description)
    .bind((!industries.is_empty()).then(|| industries.join(", ")))
    .bind(round_label(&c["latest_deal"]))
    .bind(text(&c["location"]["country"]["name"]))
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
    use super::*;

    #[test]
    fn picks_company_addresses_only() {
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(company_address(&v(&["jane.doe@spare.com", "Hello@Spare.com"])).as_deref(), Some("hello@spare.com"));
        assert_eq!(company_address(&v(&["jane@spare.com"])), None);
        assert_eq!(company_address(&v(&["support@spare.com"])), None);
        assert_eq!(company_address(&v(&["info@localhost"])), None);
    }

    #[test]
    fn maps_stages() {
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            rounds(&v(&["idea", "pre-seed", "seed", "series-a"])),
            vec![json!({"type": "SEED", "pre": true}), json!({"type": "SEED"}), json!({"type": "SERIES_A"})]
        );
        assert!(rounds(&v(&["profitable"])).is_empty());
        assert_eq!(round_label(&json!({"type": "SERIES_A", "pre": true})).as_deref(), Some("Pre-Series A"));
        assert_eq!(round_label(&json!({"type": "SEED"})).as_deref(), Some("Seed"));
        assert_eq!(round_label(&json!({"type": "GRANT"})), None);
    }

    #[test]
    fn picks_fundable_codes() {
        let ai = json!({"industries": [
            {"permalink": "artificial-intelligence", "name": "Artificial Intelligence (AI)", "industry_type": "INDUSTRY"},
            {"permalink": "artificial-intelligence-e551", "name": "Artificial Intelligence (AI)", "industry_type": "SUPER_CATEGORY"}]});
        assert_eq!(pick_code("sector", "Artificial Intelligence", &ai), Some(("super_categories", "artificial-intelligence-e551".into())));
        let fin = json!({"success": true, "data": {"industries": [{"permalink": "fintech-e067", "name": "FinTech", "industry_type": "INDUSTRY"}]}});
        assert_eq!(pick_code("sector", "Fintech", &fin), Some(("industries", "fintech-e067".into())));
        let af = json!({"locations": [
            {"permalink": "na---south-africa-south-africa", "name": "NA - South Africa"},
            {"permalink": "south-africa", "name": "South Africa", "location_type": "COUNTRY"}]});
        assert_eq!(pick_code("place", "South Africa", &af), Some(("locations", "south-africa".into())));
        assert_eq!(pick_code("place", "Nowhere", &json!({"locations": []})), None);
    }

    #[test]
    fn search_filters() {
        let b = search_body(&("industries", "fintech-e067".into()), &["africa".into()], &rounds(&["seed".into()]), 0, 3);
        assert_eq!(b["company"]["industries"][0], "fintech-e067");
        assert_eq!(b["company"]["locations"][0], "africa");
        assert_eq!(b["latest_deal"]["financing_types"][0]["type"], "SEED");
        assert_eq!(b["page_size"], 3);
        assert!(young_enough(&json!({"founded_date": null})));
        assert!(!young_enough(&json!({"founded_date": "1999-01-01T00:00:00.000Z"})));
    }

    #[test]
    fn descriptions_end_cleanly() {
        assert_eq!(short_description("Short one.", 300), "Short one.");
        let long = format!("{} Second sentence that runs on and on.", "First sentence here.".repeat(1));
        assert_eq!(short_description(&long, 30), "First sentence here.");
        assert_eq!(short_description("one two three four five six", 15), "one two three…");
    }

    #[test]
    fn metatron_addresses() {
        assert!(is_metatron_address("connector@metatron.id"));
        assert!(is_metatron_address("Nick@MetatronDAO.io"));
        assert!(!is_metatron_address("someone@gmail.com"));
    }
}
