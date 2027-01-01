//! Startups outside metatron that Kevin finds for investors (2026-12-14;
//! via Monid since 2026-12-15).
//!
//! When a paid investor's matches refresh, Kevin searches Fundable for
//! startups in their sectors, countries and stages that raised recently,
//! newest rounds first ($0.06 a company), in the investor's own region
//! first, then their continent, then anywhere. For each one Kevin finds a
//! working address via Hunter: a founder's or CEO's address first, else a
//! company address (hello@, info@ …), each checked for delivery. They are
//! saved (in the background) as `connector_network_contacts` (role
//! 'founder') under the metatron connector account, so matching and intros
//! treat them like the imported investors, and every investor can be
//! matched with them.
//!
//! Weekly fill (Nick, 2026-12-15): while metatron is small, outside finds
//! fill each paying user's weekly matches (the plan's weekly match limit:
//! Basic 3, Pro 10 since 2026-12-16), only as many as are missing. Their plan pays: the cost counts in their monthly AI
//! budget, and the fill stops once that is used up. outside_investors.rs
//! does the same for founders.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use chrono::{Datelike, Utc};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::linkedin::env_key;
use crate::monid::{self, For};
use crate::state::AppState;

/// New finds saved per run, at most.
pub(crate) const PER_RUN: usize = 10;
/// Result pages tried per search when the first ones hold only known finds.
pub(crate) const MAX_PAGES: i64 = 3;
/// A match this good counts as filled (outside startups are only shown at 60+).
const GOOD_SCORE: i32 = 60;
/// Startups only: founded in the last this many years, at most 250 staff.
const MAX_AGE_YEARS: i32 = 8;
const STAFF: &[&str] = &["1-10", "11-50", "51-100", "101-250"];
/// For the free Fundable code lookups.
const LOOKUP: For<'static> = For { user: None, role: None, tier: None, feature: "outside_founders" };

/// Company addresses only: the start of the address before the @.
pub(crate) const ROLE_ADDRESSES: &[&str] = &[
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

/// Fundable's round types for stages ("pre" = Pre-Seed). Takes "series-a",
/// "Series A" and "Pre-seed" alike.
pub(crate) fn rounds(stages: &[String]) -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    for s in stages {
        let r = match s.trim().to_lowercase().replace([' ', '_'], "-").as_str() {
            "idea" | "pre-seed" | "preseed" => json!({"type": "SEED", "pre": true}),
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

pub(crate) fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// Fundable's code for a sector or place name, looked up once (free).
/// Sectors: `("super_categories" | "industries", permalink)`;
/// places: `("locations", permalink)`.
pub(crate) async fn code(state: &AppState, kind: &str, name: &str) -> Option<(&'static str, String)> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<(&'static str, String)>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let k = format!("{kind}:{}", name.trim().to_lowercase());
    if let Some(v) = cache.lock().ok().and_then(|c| c.get(&k).cloned()) {
        return v;
    }
    let endpoint = if kind == "sector" { "/industry/search" } else { "/location/search" };
    let out = monid::run(state, "fundable", endpoint, json!({"queryParams": {"name": name.trim()}}), LOOKUP).await.ok()?;
    let found = pick_code(kind, name, &out);
    if found.is_none() {
        tracing::info!("outside finds: no Fundable {kind} for {name}");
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
/// Runs `discover` in the background, once per investor at a time: the
/// searches and email checks take a minute or more, so matching doesn't
/// wait for them. What it finds joins the investor's next refresh.
pub fn spawn_discover(state: Arc<AppState>, investor_id: Uuid) {
    static RUNNING: OnceLock<Mutex<HashSet<Uuid>>> = OnceLock::new();
    let running = RUNNING.get_or_init(|| Mutex::new(HashSet::new()));
    if !running.lock().map(|mut r| r.insert(investor_id)).unwrap_or(false) {
        return;
    }
    tokio::spawn(async move {
        discover(&state, investor_id).await;
        if let Ok(mut r) = running.lock() {
            r.remove(&investor_id);
        }
    });
}

/// Outside finds a week: the plan's weekly match limit (*_MATCH_LIMIT;
/// Nick, 2026-12-16: a match is a match, however it was found). Free gets
/// none; 0 (unlimited) fills up to `PER_RUN` a run, within the budget.
fn weekly_target(limits: (i64, i64, i64), is_basic: bool, is_pro: bool) -> i64 {
    let (_, basic, pro) = limits;
    let limit = if is_pro {
        pro
    } else if is_basic {
        basic
    } else {
        return 0;
    };
    if limit <= 0 { i64::MAX / 4 } else { limit }
}

/// How many matches are still missing this week.
fn missing(target: i64, good_this_week: i64, waiting: i64, found_this_week: i64) -> usize {
    // Good new matches and finds not matched yet fill the week; never more
    // finds in a week than the target (some score too low to be shown).
    (target - good_this_week - waiting).min(target - found_this_week).max(0) as usize
}

/// New outside finds this paying user needs now (0 when their week is
/// filled or their monthly budget is used up), at most `PER_RUN`.
pub(crate) async fn weekly_room(state: &AppState, user_id: Uuid) -> usize {
    let plan: Option<(bool, bool, String)> = sqlx::query_as(
        "SELECT COALESCE(is_basic, false), COALESCE(is_pro, false), role::text FROM users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();
    let Some((is_basic, is_pro, role)) = plan else { return 0 };
    let limits = if role == "INVESTOR" {
        (state.investor_match_limit_free, state.investor_match_limit_basic, state.investor_match_limit_pro)
    } else {
        (state.match_limit_free, state.match_limit_basic, state.match_limit_pro)
    };
    let target = weekly_target(limits, is_basic, is_pro);
    if target <= 0 {
        return 0;
    }
    // Their plan pays: nothing more once this month's budget is spent.
    if crate::ai_budget::current(state, user_id, is_basic, is_pro).await.is_some_and(|b| b.used() >= 1.0) {
        return 0;
    }
    let counts: (i64, i64, i64) = sqlx::query_as(
        r#"SELECT
             (SELECT COUNT(*) FROM kevin_matches
               WHERE for_user_id = $1 AND score >= $2 AND first_matched_at > NOW() - INTERVAL '7 days'),
             (SELECT COUNT(*) FROM connector_network_contacts c
               WHERE c.found_for = $1 AND NOT c.is_archived AND c.created_at > NOW() - INTERVAL '7 days'
                 AND NOT EXISTS (SELECT 1 FROM kevin_matches m WHERE m.for_user_id = $1 AND m.contact_id = c.id)),
             (SELECT COUNT(*) FROM connector_network_contacts
               WHERE found_for = $1 AND created_at > NOW() - INTERVAL '7 days')"#,
    )
    .bind(user_id)
    .bind(GOOD_SCORE)
    .fetch_one(&state.db)
    .await
    .unwrap_or((i64::MAX, 0, 0));
    missing(target, counts.0, counts.1, counts.2).min(PER_RUN)
}

/// Who pays for a search, for the usage table.
pub(crate) fn payer<'a>(user_id: Uuid, role: &'a str, feature: &'a str) -> For<'a> {
    For { user: Some(user_id), role: Some(role), tier: None, feature }
}

/// Where to look, in order: the user's own places (else their country),
/// the continents those are on, then anywhere: everyone is welcome, but a
/// user's own region comes first.
pub(crate) async fn place_tiers(state: &AppState, mut own: Vec<String>, country: Option<&str>) -> Vec<Vec<String>> {
    own.retain(|g| !g.trim().is_empty());
    if own.is_empty() {
        own.extend(country.and_then(crate::countries::resolve).map(|(_, name)| name.to_string()));
    }
    let mut near = vec![];
    for g in &own {
        if let Some((_, p)) = code(state, "place", g).await {
            near.push(p);
        }
    }
    let wide = continents(&own, country, &near);
    let mut tiers: Vec<Vec<String>> = vec![];
    if !near.is_empty() {
        tiers.push(near);
    }
    if !wide.is_empty() {
        tiers.push(wide);
    }
    tiers.push(vec![]);
    tiers
}

pub async fn discover(state: &AppState, investor_id: Uuid) {
    if env_key("MONID_API_KEY").is_none() {
        return;
    }
    let mut room = weekly_room(state, investor_id).await;
    if room == 0 {
        return;
    }
    let who = payer(investor_id, "INVESTOR", "outside_founders");
    let Some(owner) = metatron_connector(state).await else { return };

    #[allow(clippy::type_complexity)]
    let profile: Option<(Option<Vec<String>>, Option<Vec<String>>, Option<Vec<String>>, Option<String>)> =
        sqlx::query_as("SELECT sectors, stages, geographies, country FROM investor_profiles WHERE user_id = $1")
            .bind(investor_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();
    let Some((sectors, stages, geographies, country)) = profile else { return };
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
    let tiers = place_tiers(state, geographies.unwrap_or_default(), country.as_deref()).await;

    for sector in &sectors {
        if room == 0 {
            break;
        }
        let Some(sector) = code(state, "sector", sector).await else { continue };
        // Fundable bills per row returned: pages only as big as what's still missing.
        let size = room;
        let mut saved_any = false;
        'places: for p in &tiers {
            for page in 0..MAX_PAGES {
                let Ok(out) =
                    monid::run(state, "fundable", "/companies", search_body(&sector, p, &types, page, size), who).await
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
                    save(state, owner, investor_id, id, c, who).await;
                    room -= 1;
                    saved_any = true;
                }
                if room == 0 {
                    break 'places;
                }
                // The last page: nothing more in this area.
                if found.len() < size {
                    break;
                }
            }
            if saved_any {
                break;
            }
        }
    }
}

/// The continents (Fundable regions) of the investor's places and country,
/// leaving out what is already searched.
pub(crate) fn continents(own: &[String], country: Option<&str>, near: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for c in own.iter().map(String::as_str).chain(country) {
        let Some((code, _)) = crate::countries::resolve(c) else { continue };
        if let Some(r) = crate::countries::continent(code) {
            if !near.iter().any(|n| n == r) && !out.iter().any(|o| o == r) {
                out.push(r.to_string());
            }
        }
    }
    out
}

/// Job titles that mean the address reaches a founder.
const FOUNDER_TITLES: &[&str] = &["founder", "ceo", "chief executive", "managing director"];

/// An address to try, best first.
#[derive(Debug, PartialEq)]
pub(crate) struct Candidate {
    pub email: String,
    /// "Jane Doe, Co-Founder & CEO" for a person's address.
    pub who: Option<String>,
    /// Hunter already found it deliverable.
    pub valid: bool,
}

/// "Jane Doe, Partner" from a Hunter address.
pub(crate) fn person(e: &Value) -> Option<String> {
    let name = [text(&e["first_name"]), text(&e["last_name"])].into_iter().flatten().collect::<Vec<_>>().join(" ");
    let pos = text(&e["position"]).unwrap_or_default();
    Some(match (name.is_empty(), pos.is_empty()) {
        (false, false) => format!("{name}, {pos}"),
        (false, true) => name,
        (true, _) => pos,
    })
    .filter(|w| !w.is_empty())
}

/// The part of an address before the @, lowercase.
pub(crate) fn local_part(email: &str) -> String {
    email.trim().to_lowercase().split('@').next().unwrap_or_default().to_string()
}

/// Hunter's addresses for a domain, in the order to try them: a founder or
/// CEO first (Nick, 2026-12-15: founder first, whatever the team's size),
/// then a company address (hello@, info@ …). Help-desk and job addresses
/// (support@, jobs@ …) and other staff are never used.
fn candidates(emails: &[Value]) -> Vec<Candidate> {
    let conf = |e: &Value| e["confidence"].as_i64().unwrap_or(0);
    let mut founders: Vec<&Value> = emails
        .iter()
        .filter(|e| e["type"].as_str() == Some("personal"))
        .filter(|e| text(&e["position"]).is_some_and(|p| {
            let p = p.to_lowercase();
            FOUNDER_TITLES.iter().any(|t| p.contains(t))
        }))
        .collect();
    founders.sort_by_key(|e| -conf(e));
    let mut company: Vec<&Value> = emails
        .iter()
        .filter(|e| text(&e["value"]).is_some_and(|v| company_address(std::slice::from_ref(&v)).is_some()))
        .collect();
    company.sort_by_key(|e| -conf(e));
    founders
        .into_iter()
        .map(|e| (e, person(e)))
        .chain(company.into_iter().map(|e| (e, None)))
        .filter_map(|(e, who)| {
            Some(Candidate {
                email: text(&e["value"])?.to_lowercase(),
                who,
                valid: e["verification"]["status"].as_str() == Some("valid"),
            })
        })
        .collect()
}

/// A working address for intros: Hunter's addresses for the domain
/// ($0.0245), put in order by `order`, then each candidate is checked for
/// delivery ($0.012, free when Hunter can't tell) until one works. At most
/// three checks.
pub(crate) async fn working_address(
    state: &AppState,
    domain: &str,
    who: For<'_>,
    order: impl Fn(&[Value]) -> Vec<Candidate>,
) -> Option<Candidate> {
    let input = json!({ "domain": domain, "limit": 10 });
    let out = monid::run(state, "hunterio", "/domain-search", input, who).await.ok()?;
    let emails: Vec<Value> = out["data"]["emails"].as_array().cloned().unwrap_or_default();
    for c in order(&emails).into_iter().take(3) {
        if c.valid {
            return Some(c);
        }
        let check = json!({ "queryParams": { "email": c.email } });
        let Ok(v) = monid::run(state, "hunterio", "/email-verifier", check, who).await else { continue };
        // "accept_all": the domain takes every address, so the check can't
        // tell; bounces are caught when we send.
        if matches!(v["data"]["status"].as_str(), Some("valid") | Some("accept_all")) {
            return Some(c);
        }
    }
    None
}

/// Saves one company. One without a working address is kept archived, so
/// it is never paid for again.
async fn save(state: &AppState, owner: Uuid, investor_id: Uuid, id: Uuid, c: &Value, who: For<'_>) {
    let domain = text(&c["domain"]);
    let found = match &domain {
        Some(d) => working_address(state, d, who, candidates).await,
        None => None,
    };
    let email = found.as_ref().map(|f| f.email.clone());
    let notes = match found.as_ref().and_then(|f| f.who.as_deref()) {
        Some(who) => format!("Found by Kevin. Email: {who}"),
        None => "Found by Kevin".to_string(),
    };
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
               one_liner, sector_focus, stage_focus, geography, notes, is_archived, fundable_id, found_for)
           VALUES ($1, 'founder', $2, $3, $2, $4, $5, $6, $7, $8, $9, $12, $10, $11, $13)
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
    .bind(&notes)
    .bind(investor_id)
    .execute(&state.db)
    .await;
    if let Err(e) = r {
        tracing::warn!("outside founder save {id}: {e}");
    } else {
        let how = match &found {
            Some(f) if f.who.is_some() => "saved, founder's address",
            Some(_) => "saved, company address",
            None => "no working address, archived",
        };
        tracing::info!("outside founder {id} {name}: {how}");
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
    fn founder_address_first() {
        let emails = vec![
            json!({"value": "info@acme.io", "type": "generic", "confidence": 90}),
            json!({"value": "support@acme.io", "type": "generic", "confidence": 95}),
            json!({"value": "sam@acme.io", "type": "personal", "confidence": 99, "position": "Head of Sales"}),
            json!({"value": "Jane@acme.io", "type": "personal", "confidence": 80, "first_name": "Jane", "last_name": "Doe",
                   "position": "Co-Founder & CEO", "verification": {"status": "valid"}}),
        ];
        let c = candidates(&emails);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0], Candidate { email: "jane@acme.io".into(), who: Some("Jane Doe, Co-Founder & CEO".into()), valid: true });
        assert_eq!(c[1], Candidate { email: "info@acme.io".into(), who: None, valid: false });
        assert!(candidates(&[json!({"value": "jobs@acme.io", "type": "generic"})]).is_empty());
    }

    #[test]
    fn region_order() {
        assert_eq!(crate::countries::continent("KE"), Some("africa"));
        assert_eq!(crate::countries::continent("AT"), Some("europe"));
        assert_eq!(crate::countries::continent("BR"), Some("south-america"));
        assert_eq!(crate::countries::continent("MX"), Some("north-america"));
        assert_eq!(crate::countries::continent("AE"), Some("asia"));
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(continents(&v(&["Kenya"]), Some("KE"), &v(&["kenya"])), v(&["africa"]));
        assert_eq!(continents(&v(&["Africa"]), None, &v(&["africa"])), Vec::<String>::new());
        assert_eq!(continents(&v(&["Nigeria", "Austria"]), Some("GB"), &[]), v(&["africa", "europe"]));
    }

    #[test]
    fn weekly_fill() {
        assert_eq!(weekly_target((1, 3, 6), false, false), 0);
        assert_eq!(weekly_target((1, 3, 6), true, false), 3);
        assert_eq!(weekly_target((1, 3, 6), true, true), 6);
        assert!(weekly_target((1, 3, 0), true, true) > 1000);
        // 10 a week: 4 good matches and 2 finds waiting -> 4 more.
        assert_eq!(missing(10, 4, 2, 2), 4);
        // Already found 10 this week (some scored low): no more.
        assert_eq!(missing(10, 3, 0, 10), 0);
        assert_eq!(missing(10, 12, 0, 0), 0);
        assert_eq!(rounds(&["Series A".into(), "Pre-seed".into()]), vec![json!({"type": "SERIES_A"}), json!({"type": "SEED", "pre": true})]);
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
