//! LinkedIn data for profiles, from a data provider via Monid (we never
//! scrape LinkedIn ourselves; see monid.rs). Paid accounts get the person's
//! profile and their company's record at once. Free accounts get the profile
//! only, as a bonus while Monid's free daily lookups last, else the next day,
//! and never a paid lookup. Results are stored in `linkedin_enrichment` and
//! refreshed after `REFRESH_DAYS`, when the links change, or when a Free
//! account upgrades. What users type on metatron always wins over this data.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::state::AppState;

const REFRESH_DAYS: i64 = 180;
/// `linkedin_enrichment.provider`: fetched for a paid account, or for a Free
/// one (profile only; fetched again in full after an upgrade).
const PROVIDER: &str = "monid";
const PROVIDER_FREE: &str = "monid-free";

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Role {
    pub title: String,
    pub company: String,
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Person {
    pub name: Option<String>,
    pub headline: Option<String>,
    pub about: Option<String>,
    pub location: Option<String>,
    pub photo: Option<String>,
    pub followers: Option<i64>,
    pub current_company: Option<String>,
    pub roles: Vec<Role>,
    pub education: Vec<String>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Company {
    pub name: Option<String>,
    pub description: Option<String>,
    pub industry: Option<String>,
    pub size: Option<String>,
    pub founded: Option<i64>,
    pub hq: Option<String>,
    pub logo: Option<String>,
    pub website: Option<String>,
    pub followers: Option<i64>,
}

/// What is stored for one user.
#[derive(Default, Clone, Debug)]
pub struct Enrichment {
    pub provider: String,
    pub person: Option<Person>,
    pub company: Option<Company>,
}

impl Person {
    /// "Co-Founder | Tech at metatron Labs; before: Founder, Phoenix Eleven Capital (2019–2024)".
    /// For matching and Kevin: short, factual.
    pub fn summary(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(h) = &self.headline {
            parts.push(h.clone());
        }
        let past: Vec<String> = self
            .roles
            .iter()
            .filter(|r| r.to.is_some())
            .take(3)
            .map(|r| format!("{}, {}{}", r.title, r.company, years(r)))
            .collect();
        if !past.is_empty() {
            parts.push(format!("before: {}", past.join("; ")));
        }
        (!parts.is_empty()).then(|| parts.join(" | "))
    }
}

/// " (2019–2024)" from "February 2019" / "February 2024" or "2019-02" / "2024-02".
pub fn years(r: &Role) -> String {
    let y = |s: &Option<String>| {
        s.as_deref().and_then(|s| s.split_whitespace().last()).and_then(|t| t.split('-').next()).map(str::to_string)
    };
    match (y(&r.from), y(&r.to)) {
        (Some(a), Some(b)) if a == b => format!(" ({a})"),
        (Some(a), Some(b)) => format!(" ({a}–{b})"),
        (Some(a), None) => format!(" (since {a})"),
        _ => String::new(),
    }
}

/// The handle in a LinkedIn URL: `/in/<slug>` for `kind` "in", `/company/<slug>` for "company".
/// Stores the company's LinkedIn logo as the account logo. LinkedIn's image
/// links expire, so the image itself is saved. About $0.001 a lookup.
async fn linkedin_logo(state: &AppState, user_id: Uuid, company_slug: &str, who: crate::monid::For<'_>) -> bool {
    let input = json!({ "url": format!("https://www.linkedin.com/company/{company_slug}"), "max_cost_usd": 0.003 });
    let Ok(v) = crate::monid::run(state, "anyapi", "/linkedin.company_thin", input, who).await else { return false };
    let o = if v.is_array() { &v[0] } else { &v };
    let Some(src) = o["logoUrl"].as_str().filter(|s| s.starts_with("https://")) else { return false };
    let Ok(img) = crate::net::safe_get(src, 1024 * 1024, false).await else { return false };
    let Some((ext, mime)) = crate::net::sniff_image(&img.bytes) else { return false };
    match crate::routes::uploads::store_logo(state, user_id, img.bytes, ext, mime, "linkedin").await {
        Ok(_) => true,
        Err((_, e)) => {
            tracing::warn!("linkedin logo {user_id}: {e}");
            false
        }
    }
}

pub fn slug(url: &str, kind: &str) -> Option<String> {
    let lower = url.trim().to_ascii_lowercase();
    if !lower.contains("linkedin.com/") {
        return None;
    }
    let marker = format!("/{kind}/");
    let at = lower.find(&marker)? + marker.len();
    let s: String = url.trim()[at..].split(['/', '?', '#']).next()?.trim().to_string();
    (!s.is_empty() && s.len() <= 120).then_some(s)
}

pub async fn load(state: &AppState, user_id: Uuid) -> Option<Enrichment> {
    let row: Option<(String, Option<Value>, Option<Value>)> =
        sqlx::query_as("SELECT provider, person, company FROM linkedin_enrichment WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();
    let (provider, person, company) = row?;
    Some(Enrichment {
        provider,
        person: person.and_then(|v| serde_json::from_value(v).ok()),
        company: company.and_then(|v| serde_json::from_value(v).ok()),
    })
}

fn running() -> &'static Mutex<HashSet<Uuid>> {
    static R: OnceLock<Mutex<HashSet<Uuid>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Fetch in the background when the stored data is missing or out of date.
pub fn spawn_refresh(state: Arc<AppState>, user_id: Uuid) {
    tokio::spawn(async move { refresh(&state, user_id).await });
}

pub async fn refresh(state: &AppState, user_id: Uuid) {
    if !running().lock().map(|mut r| r.insert(user_id)).unwrap_or(false) {
        return;
    }
    struct Done(Uuid);
    impl Drop for Done {
        fn drop(&mut self) {
            if let Ok(mut r) = running().lock() {
                r.remove(&self.0);
            }
        }
    }
    let _done = Done(user_id);
    if let Err(e) = refresh_inner(state, user_id).await {
        tracing::warn!("linkedin enrichment {user_id}: {e}");
    }
}

#[derive(sqlx::FromRow)]
struct Links {
    role: String,
    name: Option<String>,
    country: Option<String>,
    person_url: Option<String>,
    company_url: Option<String>,
    website: Option<String>,
    has_logo: bool,
    /// "free", "basic" or "pro".
    tier: String,
    stored_provider: Option<String>,
    stored_person_url: Option<String>,
    stored_company_url: Option<String>,
    stored_website: Option<String>,
    fresh: Option<bool>,
    tried_recently: Option<bool>,
    /// The name lookup runs once per profile, so a match the user removed
    /// isn't filled in again.
    name_looked_up: bool,
}

/// "https://www.tlcomcapital.com/about" -> "tlcomcapital.com". None for test
/// and local domains.
pub fn domain(website: &str) -> Option<String> {
    let w = website.trim().to_ascii_lowercase();
    let w = w.split("://").last()?;
    let host = w.split(['/', '?', '#', ':']).next()?.trim_start_matches("www.").to_string();
    let tld = host.rsplit('.').next()?;
    (host.contains('.') && !matches!(tld, "test" | "local" | "localhost" | "example" | "invalid")).then_some(host)
}

/// What the company lookup adds beyond the company record.
#[derive(Default)]
struct Found {
    linkedin_url: Option<String>,
    domain: Option<String>,
    /// The name's capitals are a guess (Data Legion writes lowercase):
    /// it is stored, but never written onto the profile.
    name_guessed: bool,
}

async fn refresh_inner(state: &AppState, user_id: Uuid) -> Result<(), String> {
    let l: Option<Links> = sqlx::query_as(
        r#"SELECT u.role::text AS role,
                  NULLIF(TRIM(COALESCE(p.company_name, ip.firm_name, cp.organisation, '')), '') AS name,
                  NULLIF(TRIM(COALESCE(p.country::text, ip.country, cp.country, '')), '') AS country,
                  NULLIF(TRIM(COALESCE(u.linkedin_url, cp.linkedin_url, '')), '') AS person_url,
                  NULLIF(TRIM(COALESCE(p.company_linkedin_url, '')), '') AS company_url,
                  NULLIF(TRIM(COALESCE(p.website, ip.website, cp.website, '')), '') AS website,
                  (u.logo_url IS NOT NULL AND COALESCE(u.logo_source, '') <> 'linkedin') AS has_logo,
                  CASE WHEN COALESCE(u.is_pro, false) THEN 'pro'
                       WHEN COALESCE(u.is_basic, false) THEN 'basic' ELSE 'free' END AS tier,
                  le.provider AS stored_provider, le.person_url AS stored_person_url,
                  le.company_url AS stored_company_url, le.website AS stored_website,
                  le.fetched_at > NOW() - make_interval(days => $2::int) AS fresh,
                  le.attempted_at > NOW() - INTERVAL '1 day' AS tried_recently,
                  le.name_lookup_at IS NOT NULL AS name_looked_up
             FROM users u
             LEFT JOIN profiles p ON p.user_id = u.id
             LEFT JOIN investor_profiles ip ON ip.user_id = u.id
             LEFT JOIN connector_profiles cp ON cp.user_id = u.id
             LEFT JOIN linkedin_enrichment le ON le.user_id = u.id
            WHERE u.id = $1 AND NOT COALESCE(u.is_suspended, false)"#,
    )
    .bind(user_id)
    .bind(REFRESH_DAYS as i32)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| e.to_string())?;
    let Some(l) = l else { return Ok(()) };
    apply_name(state, user_id).await;
    if env_key("MONID_API_KEY").is_none() {
        return Ok(());
    }
    let paid = l.tier != "free";
    let person_slug = l.person_url.as_deref().and_then(|u| slug(u, "in"));
    // Company data is a paid lookup: paid accounts only.
    let company_slug = if paid { l.company_url.as_deref().and_then(|u| slug(u, "company")) } else { None };
    // Without a company LinkedIn link, the company is looked up by website.
    let site = if paid && company_slug.is_none() { l.website.as_deref().and_then(domain) } else { None };
    // Last resort: the company's exact name in its country, when it matches.
    let by_name = if paid && company_slug.is_none() && site.is_none() && !l.name_looked_up {
        match (&l.name, l.country.as_deref().and_then(crate::countries::resolve)) {
            (Some(n), Some((_, country))) if n.chars().count() >= 3 => Some((n.clone(), country.to_string())),
            _ => None,
        }
    } else {
        None
    };
    if person_slug.is_none() && company_slug.is_none() && site.is_none() && by_name.is_none() {
        return Ok(());
    }

    // Data fetched for a Free account ("monid-free": no company lookup) is
    // fetched again in full once the account pays; older providers' data is
    // replaced when it goes stale or the links change.
    let provider = if paid { PROVIDER } else { PROVIDER_FREE };
    let same_links = l.stored_person_url == l.person_url
        && (l.stored_company_url == l.company_url || l.company_url.is_none())
        && l.stored_website == l.website;
    let upgrade = paid && matches!(l.stored_provider.as_deref(), Some(PROVIDER_FREE) | Some("brightdata"));
    if same_links && l.fresh == Some(true) && !upgrade {
        return Ok(());
    }
    if l.tried_recently == Some(true) && same_links && !upgrade {
        return Ok(());
    }
    // Free accounts only get a free lookup: none left today means tomorrow
    // (attempted_at makes the next try wait a day).
    let free_left = crate::monid::free_profile_left(state, !paid).await;
    let _ = sqlx::query(
        r#"INSERT INTO linkedin_enrichment (user_id, provider, attempted_at) VALUES ($1, $2, NOW())
           ON CONFLICT (user_id) DO UPDATE SET attempted_at = NOW()"#,
    )
    .bind(user_id)
    .bind(provider)
    .execute(&state.db)
    .await;
    if !paid && !free_left {
        tracing::info!("linkedin enrichment {user_id}: no free lookup left today, retried tomorrow");
        return Ok(());
    }

    let who = crate::monid::For { user: None, role: Some(&l.role), tier: Some(&l.tier), feature: "linkedin" };
    let mut person = None;
    if let (Some(u), Some(_)) = (&l.person_url, &person_slug) {
        if free_left {
            let (p, e) = crate::monid::FREE_PROFILE;
            person = crate::monid::run(state, p, e, json!({ "url": u }), who).await.ok().map(|v| sft_person(&v));
        }
        if person.is_none() && paid {
            person = crate::monid::run(state, "datalegion", "/person/enrich/base/no-pii", json!({ "social_url": u }), who)
                .await
                .ok()
                .and_then(|v| v["matches"].get(0).map(dl_person));
        }
    }
    // Spellings we know: the LinkedIn profile's company, then the user's own.
    let known: Vec<String> = person.as_ref().and_then(|p| p.current_company.clone()).into_iter().chain(l.name.clone()).collect();
    let (mut company, mut found) = (None, Found::default());
    let company_input = if let Some(u) = &l.company_url.as_ref().filter(|_| company_slug.is_some()) {
        Some(json!({ "social_url": u }))
    } else {
        site.as_ref().map(|d| json!({ "domain": d }))
    };
    if let Some(input) = company_input {
        if let Ok(v) = crate::monid::run(state, "datalegion", "/company/enrich/base", input, who).await {
            if let Some(m) = v["matches"].get(0) {
                let (c, f) = dl_company(m, &known);
                company = Some(c);
                found = f;
            }
        }
    }
    if let Some((name, country)) = &by_name {
        let _ = sqlx::query("UPDATE linkedin_enrichment SET name_lookup_at = NOW() WHERE user_id = $1")
            .bind(user_id)
            .execute(&state.db)
            .await;
        let input = json!({ "name": name, "min_confidence": "high" });
        if let Ok(v) = crate::monid::run(state, "datalegion", "/company/enrich/base", input, who).await {
            // Only the same name, in the same country.
            if let Some(m) = v["matches"].get(0).filter(|m| same_company(m, name, country)) {
                let (c, f) = dl_company(m, std::slice::from_ref(name));
                company = Some(c);
                found = f;
            } else {
                tracing::info!("company name lookup {name} / {country}: no exact match");
            }
        }
    }

    // Stored even when nothing was found, so a wrong link isn't retried
    // until it changes or REFRESH_DAYS pass.
    let summary = person.as_ref().and_then(Person::summary);
    let company_url = l.company_url.clone().or_else(|| found.linkedin_url.clone());
    sqlx::query(
        r#"UPDATE linkedin_enrichment
              SET provider = $2, person_url = $3, company_url = $4, person = $5, company = $6,
                  summary = $7, website = $8, fetched_at = NOW()
            WHERE user_id = $1"#,
    )
    .bind(user_id)
    .bind(provider)
    .bind(&l.person_url)
    .bind(&company_url)
    .bind(person.as_ref().map(|p| json!(p)))
    .bind(company.as_ref().map(|c| json!(c)))
    .bind(&summary)
    .bind(&l.website)
    .execute(&state.db)
    .await
    .map_err(|e| e.to_string())?;

    // Fill empty links on a founder's profile (never overwrite what they typed).
    if l.role == "STARTUP" {
        let _ = sqlx::query(
            r#"UPDATE profiles
                  SET company_linkedin_url = COALESCE(NULLIF(TRIM(company_linkedin_url), ''), $2)
                WHERE user_id = $1"#,
        )
        .bind(user_id)
        .bind(&found.linkedin_url)
        .execute(&state.db)
        .await;
    }
    // No logo yet: the company's LinkedIn logo (Data Legion has no images),
    // then the company website's.
    let mut logo_done = l.has_logo;
    if !logo_done && paid {
        if let Some(s) = company_url.as_deref().and_then(|u| slug(u, "company")) {
            logo_done = linkedin_logo(state, user_id, &s, who).await;
        }
    }
    if !logo_done {
        if let Some(d) = found.domain.as_deref().or(site.as_deref()) {
            if let Ok((bytes, ext, mime)) = crate::logo::find_logo(&format!("https://{d}")).await.map_err(|_| ()).and_then(|r| if r.1 == "ico" { Err(()) } else { Ok(r) }) {
                if let Err((_, e)) = crate::routes::uploads::store_logo(state, user_id, bytes, ext, mime, "linkedin").await {
                    tracing::warn!("linkedin logo {user_id}: {e}");
                }
            }
        }
    }
    if found.name_guessed {
        let _ = sqlx::query("UPDATE linkedin_enrichment SET name_applied_at = NOW() WHERE user_id = $1 AND name_applied_at IS NULL")
            .bind(user_id)
            .execute(&state.db)
            .await;
    }
    apply_name(state, user_id).await;
    // The match card's notes are rewritten with the new facts.
    let _ = sqlx::query("DELETE FROM profile_notes WHERE user_id = $1").bind(user_id).execute(&state.db).await;
    tracing::info!(
        "linkedin enrichment {user_id}: {provider} (person {}, company {}, by website {})",
        person.is_some(),
        company.is_some(),
        site.is_some()
    );
    Ok(())
}

/// The company name as LinkedIn writes it ("metatron Labs") becomes the
/// profile's name, once: a name the user types afterwards stays.
async fn apply_name(state: &AppState, user_id: Uuid) {
    let name: Option<String> = sqlx::query_scalar(
        r#"SELECT NULLIF(TRIM(company->>'name'), '') FROM linkedin_enrichment
            WHERE user_id = $1 AND name_applied_at IS NULL AND company IS NOT NULL"#,
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten()
    .flatten();
    let Some(name) = name else { return };
    // A name that differs only in case keeps the user's spelling ("metatron Labs").
    let _ = sqlx::query("UPDATE profiles SET company_name = $2, updated_at = NOW() WHERE user_id = $1 AND LOWER(COALESCE(company_name, '')) <> LOWER($2)")
        .bind(user_id)
        .bind(&name)
        .execute(&state.db)
        .await;
    let _ = sqlx::query("UPDATE investor_profiles SET firm_name = $2, updated_at = NOW() WHERE user_id = $1 AND LOWER(COALESCE(firm_name, '')) <> LOWER($2)")
        .bind(user_id)
        .bind(&name)
        .execute(&state.db)
        .await;
    let _ = sqlx::query("UPDATE linkedin_enrichment SET name_applied_at = NOW() WHERE user_id = $1")
        .bind(user_id)
        .execute(&state.db)
        .await;
}

pub(crate) fn env_key(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn s(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// Data Legion text is `{"cleaned": "..."}`, all lowercase.
fn cleaned(v: &Value) -> Option<String> {
    s(&v["cleaned"]).or_else(|| s(v))
}

/// "eliminating asymmetry. globally" -> "Eliminating asymmetry. Globally".
fn sentence_case(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut up = true;
    for c in t.chars() {
        if up && c.is_alphabetic() {
            out.extend(c.to_uppercase());
            up = false;
        } else {
            out.push(c);
        }
        if matches!(c, '.' | '!' | '?' | '\n') {
            up = true;
        }
    }
    out
}

/// "metatron labs" -> "Metatron Labs"; "cape town" -> "Cape Town".
fn title_case(t: &str) -> String {
    t.split(' ')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The free tool's profile (`/free/linkedin/enrich`).
fn sft_person(d: &Value) -> Person {
    let roles: Vec<Role> = d["experience"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    Some(Role {
                        title: s(&e["title"])?,
                        company: s(&e["company"])?,
                        from: s(&e["startDate"]),
                        to: s(&e["endDate"]),
                    })
                })
                .take(12)
                .collect()
        })
        .unwrap_or_default();
    Person {
        name: s(&d["name"]),
        headline: s(&d["headline"]),
        about: s(&d["bio"]),
        location: s(&d["location"]),
        photo: s(&d["avatarUrl"]),
        followers: d["followers"].as_i64(),
        current_company: s(&d["company"]).or_else(|| roles.iter().find(|r| r.to.is_none()).map(|r| r.company.clone())),
        roles,
        education: d["education"]
            .as_array()
            .map(|a| a.iter().filter_map(|e| s(&e["school"])).take(4).collect())
            .unwrap_or_default(),
    }
}

/// Data Legion's person record (paid fallback): older than the free tool's
/// and lowercase, so names are title-cased and the bio sentence-cased.
fn dl_person(m: &Value) -> Person {
    let d = if m["person"].is_object() { &m["person"] } else { m };
    let roles: Vec<Role> = d["experience"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    Some(Role {
                        title: title_case(&cleaned(&e["title"])?),
                        company: title_case(&cleaned(&e["organization"]["name"])?),
                        from: s(&e["start_date"]),
                        to: s(&e["end_date"]).filter(|_| !e["current"].as_bool().unwrap_or(false)),
                    })
                })
                .take(12)
                .collect()
        })
        .unwrap_or_default();
    Person {
        name: s(&d["full_name"]).map(|n| title_case(&n)),
        headline: cleaned(&d["headline"]).map(|h| sentence_case(&h)),
        about: cleaned(&d["summary"]).map(|h| sentence_case(&h)),
        location: None,
        photo: None,
        followers: None,
        current_company: s(&d["company_name"]).map(|n| title_case(&n)),
        roles,
        education: d["education"]
            .as_array()
            .map(|a| a.iter().filter_map(|e| cleaned(&e["organization"]["name"]).map(|n| title_case(&n))).take(4).collect())
            .unwrap_or_default(),
    }
}

/// Data Legion's company record. `known` holds names as the user or their
/// LinkedIn profile writes them: used when it is the same name, so "metatron
/// Labs" isn't turned into "Metatron Labs".
fn dl_company(m: &Value, known: &[String]) -> (Company, Found) {
    let d = if m["company"].is_object() { &m["company"] } else { m };
    let raw = cleaned(&d["name"]);
    let same = raw.as_deref().and_then(|r| known.iter().map(|k| k.trim()).find(|k| r.eq_ignore_ascii_case(k)));
    let name_guessed = same.is_none();
    let name = same.map(str::to_string).or_else(|| raw.as_deref().map(title_case));
    let loc = d["locations"].as_array().and_then(|a| a.iter().find(|l| l["primary"].as_bool().unwrap_or(false)).or(a.first()));
    let hq = loc.map(|l| {
        [s(&l["city"]), s(&l["country"])].into_iter().flatten().map(|x| title_case(&x)).collect::<Vec<_>>().join(", ")
    });
    let domain = s(&d["domain"]).or_else(|| d["domains"].get(0).and_then(|x| s(&x["domain"])));
    let company = Company {
        name,
        description: cleaned(&d["description"]).or_else(|| cleaned(&d["headline"])).map(|t| sentence_case(&t)),
        industry: s(&d["industry"]).map(|i| sentence_case(&i)),
        size: s(&d["size"]).map(|x| format!("{x} employees")),
        founded: d["founded"].as_i64(),
        hq: hq.filter(|h| !h.is_empty()),
        logo: None,
        website: domain.as_ref().map(|x| format!("https://{x}")),
        followers: None,
    };
    (company, Found { linkedin_url: s(&d["linkedin_url"]), domain, name_guessed })
}

/// The name lookup's match is kept only for the same name in the same country.
fn same_company(m: &Value, name: &str, country: &str) -> bool {
    let d = if m["company"].is_object() { &m["company"] } else { m };
    let norm = |x: &str| x.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    let same_name = cleaned(&d["name"]).is_some_and(|n| norm(&n) == norm(name));
    let in_country = d["locations"]
        .as_array()
        .is_some_and(|a| a.iter().any(|l| s(&l["country"]).is_some_and(|c| c.eq_ignore_ascii_case(country))));
    same_name && in_country
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("https://www.linkedin.com/in/nick-allison/", "in").as_deref(), Some("nick-allison"));
        assert_eq!(slug("linkedin.com/company/metatron-labs?x=1", "company").as_deref(), Some("metatron-labs"));
        assert_eq!(slug("https://example.com/in/x", "in"), None);
        assert_eq!(slug("https://www.linkedin.com/company/x", "in"), None);
        assert_eq!(domain("https://www.tlcomcapital.com/about").as_deref(), Some("tlcomcapital.com"));
        assert_eq!(domain("https://lumiform.test"), None);
    }

    #[test]
    fn reads_free_profile() {
        let d = json!({"name": "Nick Allison", "headline": "Founder at metatron Labs", "company": "metatron Labs",
            "followers": 1341, "bio": "Working on it.",
            "experience": [{"title": "Founder", "company": "metatron Labs", "startDate": "2021-12", "endDate": null},
                           {"title": "Tech Consultant", "company": "Alkebulan Health", "startDate": "2020-01", "endDate": "2024-02"}],
            "education": [{"school": "St John's College", "degree": null}]});
        let p = sft_person(&d);
        assert_eq!(p.current_company.as_deref(), Some("metatron Labs"));
        assert_eq!(p.education, vec!["St John's College".to_string()]);
        assert_eq!(years(&p.roles[1]), " (2020–2024)");
        assert_eq!(p.summary().as_deref(), Some("Founder at metatron Labs | before: Tech Consultant, Alkebulan Health (2020–2024)"));
    }

    #[test]
    fn reads_company_record() {
        let m = json!({"company": {"name": {"cleaned": "metatron labs"}, "industry": "software development", "size": "1-10",
            "founded": 2021, "description": {"cleaned": "eliminating information asymmetry. globally"},
            "domains": [{"domain": "metatron.id"}], "linkedin_url": "https://www.linkedin.com/company/metatron-labs",
            "locations": [{"city": "linz", "country": "austria", "primary": true}]}});
        let (c, f) = dl_company(&m, &["Other".into(), "metatron Labs".into()]);
        assert_eq!(c.name.as_deref(), Some("metatron Labs"));
        assert_eq!(c.description.as_deref(), Some("Eliminating information asymmetry. Globally"));
        assert_eq!(c.industry.as_deref(), Some("Software development"));
        assert_eq!(c.hq.as_deref(), Some("Linz, Austria"));
        assert_eq!(c.size.as_deref(), Some("1-10 employees"));
        assert_eq!(f.domain.as_deref(), Some("metatron.id"));
        assert!(!f.name_guessed);
        let (c2, f2) = dl_company(&m, &[]);
        assert_eq!(c2.name.as_deref(), Some("Metatron Labs"));
        assert!(f2.name_guessed);
        assert!(same_company(&m, "Metatron Labs", "Austria"));
        assert!(!same_company(&m, "Metatron Labs", "Kenya"));
        assert!(!same_company(&m, "Metatron", "Austria"));
    }

    #[test]
    fn summary_line() {
        let p = Person {
            headline: Some("Founder at metatron Labs".into()),
            roles: vec![
                Role { title: "Co-Founder".into(), company: "metatron Labs".into(), from: Some("December 2021".into()), to: None },
                Role { title: "Founder".into(), company: "Phoenix Eleven Capital".into(), from: Some("February 2019".into()), to: Some("February 2024".into()) },
            ],
            ..Default::default()
        };
        assert_eq!(
            p.summary().as_deref(),
            Some("Founder at metatron Labs | before: Founder, Phoenix Eleven Capital (2019–2024)")
        );
    }
}

// ---- HTTP ----

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use axum_extra::headers::{authorization::Bearer, Authorization};
use axum_extra::TypedHeader;

pub fn router() -> Router<Arc<AppState>> {
    Router::new().route("/me", get(me).put(update_me)).route("/backfill", post(backfill))
}

/// GET /linkedin/me — what was found for the signed-in user (profile page).
async fn me(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let user = crate::identity::require_user(&state, bearer.token()).await?;
    spawn_refresh(state.clone(), user.id);
    Ok(Json(me_json(&state, user.id).await))
}

#[derive(sqlx::FromRow)]
struct Mine {
    first_name: Option<String>,
    last_name: Option<String>,
    headline: Option<String>,
    company_tagline: Option<String>,
    company_name: Option<String>,
    person_url: Option<String>,
    company_url: Option<String>,
    logo_url: Option<String>,
}

/// LinkedIn data with the user's own edits on top: their account name,
/// headline, company name and tagline win over LinkedIn's.
async fn me_json(state: &AppState, user_id: Uuid) -> Value {
    let e = load(state, user_id).await.unwrap_or_default();
    let m: Option<Mine> = sqlx::query_as(
        r#"SELECT u.first_name, u.last_name, u.headline, u.company_tagline,
                  NULLIF(TRIM(COALESCE(p.company_name, ip.firm_name, cp.organisation, '')), '') AS company_name,
                  NULLIF(TRIM(COALESCE(u.linkedin_url, cp.linkedin_url, le.person_url, '')), '') AS person_url,
                  COALESCE(NULLIF(TRIM(p.company_linkedin_url), ''), le.company_url) AS company_url,
                  u.logo_url
             FROM users u
             LEFT JOIN profiles p ON p.user_id = u.id
             LEFT JOIN investor_profiles ip ON ip.user_id = u.id
             LEFT JOIN connector_profiles cp ON cp.user_id = u.id
             LEFT JOIN linkedin_enrichment le ON le.user_id = u.id
            WHERE u.id = $1"#,
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();
    let Some(m) = m else { return json!({}) };
    let full = |f: &Option<String>, l: &Option<String>| {
        let n = format!("{} {}", f.as_deref().unwrap_or("").trim(), l.as_deref().unwrap_or("").trim());
        let n = n.trim().to_string();
        (!n.is_empty()).then_some(n)
    };
    let p = e.person.as_ref();
    // Monid's company data has no images: show the account's logo (uploaded,
    // or the one found on the company website) when LinkedIn has none.
    let company = e.company.clone().map(|mut c| {
        if c.logo.is_none() {
            c.logo = m.logo_url.clone();
        }
        c
    });
    let c = company.as_ref();
    json!({
        "person": p,
        "company": c,
        "person_url": m.person_url,
        "company_url": m.company_url,
        "name": full(&m.first_name, &m.last_name).or_else(|| p.and_then(|p| p.name.clone())),
        "headline": m.headline.clone().or_else(|| p.and_then(|p| p.headline.clone())),
        "company_name": m.company_name.clone().or_else(|| c.and_then(|c| c.name.clone())),
        "company_tagline": m.company_tagline.clone().or_else(|| c.and_then(|c| c.description.clone())),
    })
}

#[derive(Deserialize)]
struct UpdateMe {
    name: Option<String>,
    headline: Option<String>,
    company_tagline: Option<String>,
}

/// PUT /linkedin/me — the user's own name, headline or company tagline.
/// An empty headline or tagline goes back to LinkedIn's.
async fn update_me(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(b): Json<UpdateMe>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let user = crate::identity::require_user(&state, bearer.token()).await?;
    let clip = |v: &str, max: usize| v.trim().chars().take(max).collect::<String>();
    let err = |e: sqlx::Error| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    if let Some(n) = &b.name {
        let n = clip(n, 120);
        if n.is_empty() {
            return Err((StatusCode::BAD_REQUEST, "Enter your name.".into()));
        }
        let (first, last) = match n.split_once(' ') {
            Some((f, l)) => (f.trim().to_string(), l.trim().to_string()),
            None => (n.clone(), String::new()),
        };
        sqlx::query("UPDATE users SET first_name = $2, last_name = NULLIF($3, '') WHERE id = $1")
            .bind(user.id)
            .bind(first)
            .bind(last)
            .execute(&state.db)
            .await
            .map_err(err)?;
    }
    if let Some(h) = &b.headline {
        sqlx::query("UPDATE users SET headline = NULLIF($2, '') WHERE id = $1")
            .bind(user.id)
            .bind(clip(h, 220))
            .execute(&state.db)
            .await
            .map_err(err)?;
    }
    if let Some(t) = &b.company_tagline {
        sqlx::query("UPDATE users SET company_tagline = NULLIF($2, '') WHERE id = $1")
            .bind(user.id)
            .bind(clip(t, 300))
            .execute(&state.db)
            .await
            .map_err(err)?;
    }
    // Kevin's card notes use these.
    let _ = sqlx::query("DELETE FROM profile_notes WHERE user_id = $1").bind(user.id).execute(&state.db).await;
    Ok(Json(me_json(&state, user.id).await))
}

/// POST /linkedin/backfill (x-cron-secret) — enrich every profile that has a
/// LinkedIn link or a website, one at a time. Returns at once; the work runs
/// in the background.
async fn backfill(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Result<Json<Value>, (StatusCode, String)> {
    let expected = state.cron_secret.as_deref().filter(|s| !s.is_empty()).ok_or((StatusCode::SERVICE_UNAVAILABLE, "CRON_SECRET not configured".to_string()))?;
    if headers.get("x-cron-secret").and_then(|v| v.to_str().ok()) != Some(expected) {
        return Err((StatusCode::UNAUTHORIZED, "invalid cron secret".into()));
    }
    let ids: Vec<Uuid> = sqlx::query_scalar(
        r#"SELECT u.id FROM users u
             LEFT JOIN profiles p ON p.user_id = u.id
             LEFT JOIN investor_profiles ip ON ip.user_id = u.id
             LEFT JOIN connector_profiles cp ON cp.user_id = u.id
            WHERE NOT COALESCE(u.is_suspended, false)
              AND COALESCE(NULLIF(TRIM(u.linkedin_url), ''), NULLIF(TRIM(cp.linkedin_url), ''),
                           NULLIF(TRIM(p.company_linkedin_url), ''), NULLIF(TRIM(p.website), ''),
                           NULLIF(TRIM(ip.website), ''), NULLIF(TRIM(cp.website), '')) IS NOT NULL
               OR (NULLIF(TRIM(COALESCE(p.company_name, ip.firm_name, cp.organisation, '')), '') IS NOT NULL
                   AND NULLIF(TRIM(COALESCE(p.country::text, ip.country, cp.country, '')), '') IS NOT NULL)
            ORDER BY u.created_at"#,
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let n = ids.len();
    tokio::spawn(async move {
        for id in ids {
            refresh(&state, id).await;
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        tracing::info!("linkedin backfill done ({n} profiles)");
    });
    Ok(Json(json!({ "queued": n })))
}
