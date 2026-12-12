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
const CORESIGNAL: &str = "https://api.coresignal.com/cdapi/v2";
const BRIGHTDATA: &str = "https://api.brightdata.com/datasets/v3";
const BD_PEOPLE: &str = "gd_l1viktl72bvl7bjuj0";
const BD_COMPANY: &str = "gd_l1vikfnt1wgvvqz95w";
/// Coresignal's firewall refuses requests without a browser-like user agent.
const USER_AGENT: &str = "metatron/1.0 (+https://metatron.id)";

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
    person_url: Option<String>,
    company_url: Option<String>,
    paid: bool,
    stored_provider: Option<String>,
    stored_person_url: Option<String>,
    stored_company_url: Option<String>,
    fresh: Option<bool>,
    tried_recently: Option<bool>,
}

async fn refresh_inner(state: &AppState, user_id: Uuid) -> Result<(), String> {
    let l: Option<Links> = sqlx::query_as(
        r#"SELECT NULLIF(TRIM(COALESCE(u.linkedin_url, cp.linkedin_url, '')), '') AS person_url,
                  NULLIF(TRIM(COALESCE(p.company_linkedin_url, '')), '') AS company_url,
                  (COALESCE(u.is_basic, false) OR COALESCE(u.is_pro, false)) AS paid,
                  le.provider AS stored_provider, le.person_url AS stored_person_url,
                  le.company_url AS stored_company_url,
                  le.fetched_at > NOW() - make_interval(days => $2::int) AS fresh,
                  le.attempted_at > NOW() - INTERVAL '1 day' AS tried_recently
             FROM users u
             LEFT JOIN profiles p ON p.user_id = u.id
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
    let person_slug = l.person_url.as_deref().and_then(|u| slug(u, "in"));
    let company_slug = l.company_url.as_deref().and_then(|u| slug(u, "company"));
    if person_slug.is_none() && company_slug.is_none() {
        return Ok(());
    }

    let cs_key = env_key("CORESIGNAL_API_KEY");
    let bd_key = env_key("BRIGHTDATA_API_KEY");
    let mut provider = if l.paid && cs_key.is_some() && coresignal_room(state).await {
        "coresignal"
    } else if bd_key.is_some() {
        "brightdata"
    } else {
        return Ok(());
    };
    // Paid accounts without Coresignal room fall back to Bright Data, but
    // never replace better data already stored.
    let same_links = l.stored_person_url == l.person_url && l.stored_company_url == l.company_url;
    let upgrade = provider == "coresignal" && l.stored_provider.as_deref() == Some("brightdata");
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
    if provider == "coresignal" {
        let key = cs_key.as_deref().unwrap_or_default();
        if let Some(s) = &person_slug {
            person = coresignal_person(state, key, s).await;
        }
        if let Some(s) = &company_slug {
            company = coresignal_company(state, key, s).await;
        }
        if person.is_none() && company.is_none() && bd_key.is_some() {
            provider = "brightdata";
        }
    }
    if provider == "brightdata" {
        let key = bd_key.as_deref().unwrap_or_default();
        if let Some(u) = &l.person_url {
            if person_slug.is_some() {
                person = brightdata(state, key, BD_PEOPLE, u).await.map(|v| bd_person(&v));
            }
        }
        if let Some(u) = &l.company_url {
            if company_slug.is_some() {
                company = brightdata(state, key, BD_COMPANY, u).await.map(|v| bd_company(&v));
            }
        }
    }
    // Stored even when nothing was found, so a wrong link isn't retried
    // until it changes or REFRESH_DAYS pass.
    let summary = person.as_ref().and_then(Person::summary);
    sqlx::query(
        r#"UPDATE linkedin_enrichment
              SET provider = $2, person_url = $3, company_url = $4, person = $5, company = $6,
                  summary = $7, fetched_at = NOW()
            WHERE user_id = $1"#,
    )
    .bind(user_id)
    .bind(provider)
    .bind(&l.person_url)
    .bind(&l.company_url)
    .bind(person.as_ref().map(|p| json!(p)))
    .bind(company.as_ref().map(|c| json!(c)))
    .bind(&summary)
    .execute(&state.db)
    .await
    .map_err(|e| e.to_string())?;
    // The match card's notes are rewritten with the new facts.
    let _ = sqlx::query("DELETE FROM profile_notes WHERE user_id = $1").bind(user_id).execute(&state.db).await;
    tracing::info!("linkedin enrichment {user_id}: {provider} (person {}, company {})", person.is_some(), company.is_some());
    Ok(())
}

fn env_key(name: &str) -> Option<String> {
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

async fn coresignal_get(state: &AppState, key: &str, path: &str) -> Option<Value> {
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
