//! LinkedIn data for profiles, from a data provider (we never scrape LinkedIn
//! ourselves). Paid accounts use Coresignal: fast, with headline and career
//! history. Free accounts use Bright Data: cheaper and slower, often without
//! the headline or past roles. Results are stored in `linkedin_enrichment`
//! and refreshed after `REFRESH_DAYS`, when the links change, or when a Free
//! account upgrades. What users type on metatron always wins over this data.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::state::AppState;

const REFRESH_DAYS: i64 = 180;
/// Coresignal profiles fetched per calendar month, at most (env CORESIGNAL_MONTHLY_LIMIT).
const CORESIGNAL_MONTHLY_DEFAULT: i64 = 125;
pub(crate) const CORESIGNAL: &str = "https://api.coresignal.com/cdapi/v2";
const BRIGHTDATA: &str = "https://api.brightdata.com/datasets/v3";
const BD_PEOPLE: &str = "gd_l1viktl72bvl7bjuj0";
const BD_COMPANY: &str = "gd_l1vikfnt1wgvvqz95w";
/// Coresignal's firewall refuses requests without a browser-like user agent.
pub(crate) const USER_AGENT: &str = "metatron/1.0 (+https://metatron.id)";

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

/// " (2019–2024)" from "February 2019" / "February 2024".
pub fn years(r: &Role) -> String {
    let y = |s: &Option<String>| s.as_deref().and_then(|s| s.split_whitespace().last()).map(str::to_string);
    match (y(&r.from), y(&r.to)) {
        (Some(a), Some(b)) if a == b => format!(" ({a})"),
        (Some(a), Some(b)) => format!(" ({a}–{b})"),
        (Some(a), None) => format!(" (since {a})"),
        _ => String::new(),
    }
}

/// The handle in a LinkedIn URL: `/in/<slug>` for `kind` "in", `/company/<slug>` for "company".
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
    paid: bool,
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

/// What the website lookup adds beyond the company record.
#[derive(Default)]
struct Found {
    linkedin_url: Option<String>,
    logo: Option<Vec<u8>>,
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
                  (COALESCE(u.is_basic, false) OR COALESCE(u.is_pro, false)) AS paid,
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
    let person_slug = l.person_url.as_deref().and_then(|u| slug(u, "in"));
    let company_slug = l.company_url.as_deref().and_then(|u| slug(u, "company"));
    // Without a company LinkedIn link, the company is looked up by website.
    let site = if company_slug.is_none() { l.website.as_deref().and_then(domain) } else { None };
    // Last resort: the company's exact name in its country, when exactly one
    // company matches.
    let by_name = if company_slug.is_none() && site.is_none() && !l.name_looked_up {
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

    let cs_key = env_key("CORESIGNAL_API_KEY");
    let bd_key = env_key("BRIGHTDATA_API_KEY");
    let cs_ok = cs_key.is_some() && coresignal_room(state).await;
    let mut provider = if l.paid && cs_ok {
        "coresignal"
    } else if bd_key.is_some() {
        "brightdata"
    } else if cs_ok && (site.is_some() || by_name.is_some()) {
        "coresignal"
    } else {
        return Ok(());
    };
    // Paid accounts without Coresignal room fall back to Bright Data, but
    // never replace better data already stored.
    let same_links = l.stored_person_url == l.person_url
        && (l.stored_company_url == l.company_url || company_slug.is_none())
        && l.stored_website == l.website;
    let upgrade = provider == "coresignal" && l.stored_provider.as_deref() == Some("brightdata") && l.paid;
    if same_links && l.fresh == Some(true) && !upgrade {
        return Ok(());
    }
    if l.tried_recently == Some(true) && same_links && !upgrade {
        return Ok(());
    }
    if provider == "brightdata" && same_links && l.stored_provider.as_deref() == Some("coresignal") && l.fresh == Some(true) {
        return Ok(());
    }

    let _ = sqlx::query(
        r#"INSERT INTO linkedin_enrichment (user_id, provider, attempted_at) VALUES ($1, $2, NOW())
           ON CONFLICT (user_id) DO UPDATE SET attempted_at = NOW()"#,
    )
    .bind(user_id)
    .bind(provider)
    .execute(&state.db)
    .await;

    let (mut person, mut company) = (None, None);
    let mut found = Found::default();
    // Website lookup (Coresignal only; Bright Data needs a LinkedIn link).
    if let (Some(site), true) = (&site, cs_ok) {
        if let Some((c, f)) = coresignal_by_website(state, cs_key.as_deref().unwrap_or_default(), site).await {
            company = Some(c);
            found = f;
        }
    }
    if let (Some((name, country)), true) = (&by_name, cs_ok) {
        let _ = sqlx::query("UPDATE linkedin_enrichment SET name_lookup_at = NOW() WHERE user_id = $1")
            .bind(user_id)
            .execute(&state.db)
            .await;
        if let Some((c, f)) = coresignal_by_name(state, cs_key.as_deref().unwrap_or_default(), name, country).await {
            company = Some(c);
            found = f;
        }
    }
    if provider == "coresignal" {
        let key = cs_key.as_deref().unwrap_or_default();
        if let Some(s) = &person_slug {
            person = coresignal_person(state, key, s).await;
        }
        if let Some(s) = &company_slug {
            company = coresignal_company(state, key, s).await;
        }
        if person.is_none() && company.is_none() && bd_key.is_some() && (person_slug.is_some() || company_slug.is_some()) {
            provider = "brightdata";
        }
    }
    if provider == "brightdata" {
        let key = bd_key.as_deref().unwrap_or_default();
        if let (Some(u), Some(_)) = (&l.person_url, &person_slug) {
            person = brightdata(state, key, BD_PEOPLE, u).await.map(|v| bd_person(&v));
        }
        if let (Some(u), Some(_)) = (&l.company_url, &company_slug) {
            company = brightdata(state, key, BD_COMPANY, u).await.map(|v| bd_company(&v));
        }
    }
    if company.is_some() && (site.is_some() || by_name.is_some()) && person.is_none() && provider == "brightdata" {
        // Only the website lookup found anything: that came from Coresignal.
        provider = "coresignal";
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
    // The company logo becomes the profile logo when there is none.
    if !l.has_logo && company.is_some() {
        let bytes = match found.logo.take() {
            Some(b) => Some(b),
            None => match company.as_ref().and_then(|c| c.logo.clone()) {
                Some(url) => download(state, &url).await,
                None => None,
            },
        };
        if let Some(bytes) = bytes {
            if let Some((ext, mime)) = crate::net::sniff_image(&bytes).filter(|(ext, _)| *ext != "ico") {
                if let Err((_, e)) =
                    crate::routes::uploads::store_logo(state, user_id, bytes, ext, mime, "linkedin").await
                {
                    tracing::warn!("linkedin logo {user_id}: {e}");
                }
            }
        }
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
    let _ = sqlx::query("UPDATE profiles SET company_name = $2, updated_at = NOW() WHERE user_id = $1 AND company_name IS DISTINCT FROM $2")
        .bind(user_id)
        .bind(&name)
        .execute(&state.db)
        .await;
    let _ = sqlx::query("UPDATE investor_profiles SET firm_name = $2, updated_at = NOW() WHERE user_id = $1 AND firm_name IS DISTINCT FROM $2")
        .bind(user_id)
        .bind(&name)
        .execute(&state.db)
        .await;
    let _ = sqlx::query("UPDATE linkedin_enrichment SET name_applied_at = NOW() WHERE user_id = $1")
        .bind(user_id)
        .execute(&state.db)
        .await;
}

async fn download(state: &AppState, url: &str) -> Option<Vec<u8>> {
    let r = state.http_client.get(url).timeout(Duration::from_secs(20)).send().await.ok()?;
    if !r.status().is_success() {
        return None;
    }
    let b = r.bytes().await.ok()?;
    (b.len() <= 2 * 1024 * 1024).then(|| b.to_vec())
}

/// Company by website (Coresignal multi-source, 20 credits): the record plus
/// its LinkedIn and X links and the logo image.
async fn coresignal_by_website(state: &AppState, key: &str, site: &str) -> Option<(Company, Found)> {
    let d = coresignal_get(state, key, &format!("/company_multi_source/enrich?website={}", urlencoding::encode(site))).await?;
    Some(parse_multi(&d))
}

/// Company by exact name in a country: free search, then one record (20
/// credits) only when exactly one company matches.
async fn coresignal_by_name(state: &AppState, key: &str, name: &str, country: &str) -> Option<(Company, Found)> {
    let body = json!({"query": {"bool": {"must": [
        {"match_phrase": {"company_name": name}},
        {"match_phrase": {"hq_country": country}}
    ]}}});
    let resp = state
        .http_client
        .post(format!("{CORESIGNAL}/company_multi_source/search/es_dsl"))
        .header("apikey", key)
        .header("user-agent", USER_AGENT)
        .json(&body)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .ok()?;
    let ids: Vec<i64> = resp.json().await.ok()?;
    let [id] = ids.as_slice() else {
        tracing::info!("coresignal name search {name} / {country}: {} matches", ids.len());
        return None;
    };
    let d = coresignal_get(state, key, &format!("/company_multi_source/collect/{id}")).await?;
    // match_phrase also matches longer names ("EDiA Solutions"): keep exact names only.
    let got = d["company_name"].as_str().unwrap_or_default();
    let norm = |x: &str| x.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    if norm(got) != norm(name) && !d["company_name_alias"].as_array().is_some_and(|a| a.iter().any(|v| v.as_str().is_some_and(|v| norm(v) == norm(name)))) {
        tracing::info!("coresignal name search {name}: found {got}, not the same name");
        return None;
    }
    Some(parse_multi(&d))
}

fn parse_multi(d: &Value) -> (Company, Found) {
    use base64::Engine;
    let logo = d["company_logo"]
        .as_str()
        .and_then(|b| base64::engine::general_purpose::STANDARD.decode(b.trim()).ok())
        .filter(|b| !b.is_empty() && b.len() <= 2 * 1024 * 1024);
    let company = Company {
        name: s(&d["company_name"]),
        description: s(&d["description"]),
        industry: s(&d["industry"]),
        size: s(&d["size_range"]),
        founded: d["founded_year"].as_i64().or_else(|| d["founded_year"].as_str().and_then(|x| x.trim().parse().ok())),
        hq: s(&d["hq_location"]).or_else(|| s(&d["hq_country"])),
        logo: s(&d["company_logo_url"]),
        website: s(&d["website"]),
        followers: d["followers_count_linkedin"].as_i64(),
    };
    let found = Found {
        linkedin_url: s(&d["linkedin_url"]).or_else(|| s(&d["canonical_linkedin_url"])),
        logo,
    };
    (company, found)
}

pub(crate) fn env_key(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

async fn coresignal_room(state: &AppState) -> bool {
    let limit = std::env::var("CORESIGNAL_MONTHLY_LIMIT")
        .ok()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .unwrap_or(CORESIGNAL_MONTHLY_DEFAULT);
    let used: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM linkedin_enrichment WHERE provider = 'coresignal' AND fetched_at >= date_trunc('month', NOW())",
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(i64::MAX);
    used < limit
}

fn s(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

pub(crate) async fn coresignal_get(state: &AppState, key: &str, path: &str) -> Option<Value> {
    let resp = state
        .http_client
        .get(format!("{CORESIGNAL}{path}"))
        .header("apikey", key)
        .header("accept", "application/json")
        .header("user-agent", USER_AGENT)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        tracing::info!("coresignal {path}: {}", resp.status());
        return None;
    }
    resp.json().await.ok()
}

async fn coresignal_person(state: &AppState, key: &str, slug: &str) -> Option<Person> {
    let d = coresignal_get(state, key, &format!("/employee_base/collect/{}", urlencoding::encode(slug))).await?;
    let mut exp: Vec<&Value> = d["experience"]
        .as_array()
        .map(|a| a.iter().filter(|e| e["deleted"].as_i64().unwrap_or(0) == 0).collect())
        .unwrap_or_default();
    exp.sort_by_key(|e| e["order_in_profile"].as_i64().unwrap_or(i64::MAX));
    let roles: Vec<Role> = exp
        .iter()
        .filter_map(|e| {
            Some(Role {
                title: s(&e["title"])?,
                company: s(&e["company_name"])?,
                from: s(&e["date_from"]),
                to: s(&e["date_to"]),
            })
        })
        .take(12)
        .collect();
    let education = d["education"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|e| e["deleted"].as_i64().unwrap_or(0) == 0)
                .filter_map(|e| s(&e["institution"]))
                .take(4)
                .collect()
        })
        .unwrap_or_default();
    Some(Person {
        name: s(&d["full_name"]),
        headline: s(&d["headline"]),
        about: s(&d["summary"]),
        location: s(&d["location"]),
        photo: s(&d["profile_photo_url"]),
        followers: d["follower_count"].as_i64(),
        current_company: roles.iter().find(|r| r.to.is_none()).map(|r| r.company.clone()),
        roles,
        education,
    })
}

async fn coresignal_company(state: &AppState, key: &str, slug: &str) -> Option<Company> {
    let d = coresignal_get(state, key, &format!("/company_base/collect/{}", urlencoding::encode(slug))).await?;
    Some(Company {
        name: s(&d["name"]),
        description: s(&d["description"]),
        industry: s(&d["industry"]),
        size: s(&d["size"]),
        founded: d["founded"].as_i64().or_else(|| d["founded"].as_str().and_then(|x| x.trim().parse().ok())),
        hq: s(&d["headquarters_new_address"]).or_else(|| s(&d["headquarters_country_parsed"])),
        logo: s(&d["logo_url"]),
        website: s(&d["website"]),
        followers: d["followers"].as_i64(),
    })
}

/// One Bright Data record: trigger a collection, wait for it (people take
/// about a minute), then read it.
async fn brightdata(state: &AppState, key: &str, dataset: &str, url: &str) -> Option<Value> {
    let auth = format!("Bearer {key}");
    let trig: Value = state
        .http_client
        .post(format!("{BRIGHTDATA}/trigger?dataset_id={dataset}&format=json"))
        .header("authorization", &auth)
        .json(&json!([{ "url": url }]))
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let Some(sid) = trig["snapshot_id"].as_str().map(str::to_string) else {
        tracing::info!("brightdata trigger: {trig}");
        return None;
    };
    for _ in 0..36 {
        tokio::time::sleep(Duration::from_secs(10)).await;
        let p: Value = state
            .http_client
            .get(format!("{BRIGHTDATA}/progress/{sid}"))
            .header("authorization", &auth)
            .send()
            .await
            .ok()?
            .json()
            .await
            .ok()?;
        match p["status"].as_str() {
            Some("ready") => break,
            Some("failed") => return None,
            _ => {}
        }
    }
    let v: Value = state
        .http_client
        .get(format!("{BRIGHTDATA}/snapshot/{sid}?format=json"))
        .header("authorization", &auth)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let rec = v.as_array().and_then(|a| a.first()).cloned().unwrap_or(v);
    (rec.is_object() && rec.get("error").is_none() && rec.get("name").is_some()).then_some(rec)
}

fn bd_person(d: &Value) -> Person {
    let roles: Vec<Role> = d["experience"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    Some(Role {
                        title: s(&e["title"])?,
                        company: s(&e["company"])?,
                        from: s(&e["start_date"]),
                        to: s(&e["end_date"]).filter(|t| !t.eq_ignore_ascii_case("present")),
                    })
                })
                .take(12)
                .collect()
        })
        .unwrap_or_default();
    Person {
        name: s(&d["name"]),
        headline: s(&d["position"]),
        about: s(&d["about"]),
        location: s(&d["city"]).or_else(|| s(&d["country_code"])),
        photo: s(&d["avatar"]).filter(|_| !d["default_avatar"].as_bool().unwrap_or(false)),
        followers: d["followers"].as_i64(),
        current_company: s(&d["current_company_name"]).or_else(|| s(&d["current_company"]["name"])),
        roles,
        education: d["education"]
            .as_array()
            .map(|a| a.iter().filter_map(|e| s(&e["title"])).take(4).collect())
            .unwrap_or_default(),
    }
}

fn bd_company(d: &Value) -> Company {
    Company {
        name: s(&d["name"]),
        description: s(&d["about"]).or_else(|| s(&d["description"])),
        industry: s(&d["industries"]),
        size: s(&d["company_size"]),
        founded: d["founded"].as_i64(),
        hq: s(&d["headquarters"]),
        logo: s(&d["logo"]),
        website: s(&d["website"]),
        followers: d["followers"].as_i64(),
    }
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
}

/// LinkedIn data with the user's own edits on top: their account name,
/// headline, company name and tagline win over LinkedIn's.
async fn me_json(state: &AppState, user_id: Uuid) -> Value {
    let e = load(state, user_id).await.unwrap_or_default();
    let m: Option<Mine> = sqlx::query_as(
        r#"SELECT u.first_name, u.last_name, u.headline, u.company_tagline,
                  NULLIF(TRIM(COALESCE(p.company_name, ip.firm_name, cp.organisation, '')), '') AS company_name,
                  NULLIF(TRIM(COALESCE(u.linkedin_url, cp.linkedin_url, le.person_url, '')), '') AS person_url,
                  COALESCE(NULLIF(TRIM(p.company_linkedin_url), ''), le.company_url) AS company_url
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
    let c = e.company.as_ref();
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
