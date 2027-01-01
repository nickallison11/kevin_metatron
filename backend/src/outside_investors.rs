//! Investors outside metatron that Kevin finds for founders (2026-12-15).
//!
//! The founder side of the weekly fill (see outside_founders.rs): while
//! metatron is small, a paying founder's weekly matches (Basic 10, Pro 25)
//! are filled with investors found on Fundable, by what they invested in:
//! the founder's sectors, startups in the founder's country (then
//! continent, then anywhere), the founder's round or the one next to it,
//! in the last two years. $0.06 an investor, paid from the founder's
//! monthly budget.
//!
//! The address (Nick, 2026-12-15): the firm's deal-flow address first
//! (deals@, pitch@ … it is there for founders), else a named person on the
//! investment team (a partner at a small fund, a principal, associate or
//! analyst at a bigger one), else the firm's general address. Each is
//! checked for delivery. Saved as `connector_network_contacts` (role
//! 'investor') under the metatron connector account, so matching, intros,
//! opt-outs and claims work as for the imported investors.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};

use chrono::{Datelike, Utc};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::linkedin::env_key;
use crate::monid::{self, For};
use crate::outside_founders::{
    code, local_part, metatron_connector, payer, person, place_tiers, rounds, short_description, text,
    weekly_room, working_address, Candidate, MAX_PAGES, ROLE_ADDRESSES,
};
use crate::state::AppState;

/// A firm's own inbox for pitches: the start of the address before the @.
const DEAL_FLOW: &[&str] = &[
    "deals", "deal", "dealflow", "pitch", "pitches", "submissions", "submit", "apply", "startups", "founders",
    "investments", "proposals", "opportunities",
];
/// Who decides at a small fund.
const PARTNER_TITLES: &[&str] = &["partner", "managing director", "founder", "chief investment officer"];
/// Who finds startups at a bigger fund.
const TEAM_TITLES: &[&str] =
    &["principal", "associate", "analyst", "investment manager", "investment director", "vice president", "scout"];
/// Titles that contain the words above but aren't the investment team.
const NOT_TEAM: &[&str] = &[
    "operating", "operations", "limited partner", "partnership", "talent", "platform", "community", "marketing", "research",
    "finance", "accounting", "legal", "compliance", "people", "human resources", "administrat", "communications",
];
/// Investors with at least this many deals matching the founder (2 left
/// out nearly every Africa CleanTech investor, 2026-12-15).
const MIN_DEALS: i64 = 1;

/// The founder's round and the ones next to it: an investor who does seed
/// also does pre-seed.
fn founder_rounds(stage: Option<&str>) -> Vec<Value> {
    let s = stage.unwrap_or_default().trim().to_lowercase().replace([' ', '_'], "-");
    let near: &[&str] = match s.as_str() {
        "idea" | "pre-seed" | "preseed" => &["pre-seed", "seed"],
        "seed" => &["pre-seed", "seed", "series-a"],
        "series-a" => &["seed", "series-a", "series-b"],
        "series-b" => &["series-a", "series-b", "series-c"],
        "series-c" => &["series-b", "series-c", "growth"],
        "growth" => &["series-c", "growth"],
        _ => &[],
    };
    rounds(&near.iter().map(|x| x.to_string()).collect::<Vec<_>>())
}

/// Runs `discover` in the background, once per founder at a time; what it
/// finds joins the founder's next match refresh.
pub fn spawn_discover(state: Arc<AppState>, founder_id: Uuid) {
    static RUNNING: OnceLock<Mutex<HashSet<Uuid>>> = OnceLock::new();
    let running = RUNNING.get_or_init(|| Mutex::new(HashSet::new()));
    if !running.lock().map(|mut r| r.insert(founder_id)).unwrap_or(false) {
        return;
    }
    tokio::spawn(async move {
        discover(&state, founder_id).await;
        if let Ok(mut r) = running.lock() {
            r.remove(&founder_id);
        }
    });
}

fn search_body(sector: &(&str, String), places: &[String], types: &[Value], page: i64, size: usize) -> Value {
    let since = Utc::now().date_naive().with_year(Utc::now().year() - 2).unwrap_or_default();
    let mut deals = json!({ "deal_start_date": since.to_string(), "min_matching_deals": MIN_DEALS });
    deals[sector.0] = json!([sector.1]);
    if !places.is_empty() {
        deals["locations"] = json!(places);
    }
    if !types.is_empty() {
        deals["financing_types"] = json!(types);
    }
    json!({ "company_investments": deals, "sort_by": "matching_deals", "page": page, "page_size": size })
}

/// Finds and saves the investors this founder's week is missing. Quiet on
/// any failure: matching goes on with what is already saved.
pub async fn discover(state: &AppState, founder_id: Uuid) {
    if env_key("MONID_API_KEY").is_none() {
        return;
    }
    let mut room = weekly_room(state, founder_id).await;
    if room == 0 {
        return;
    }
    let who = payer(founder_id, "STARTUP", "outside_investors");
    let Some(owner) = metatron_connector(state).await else { return };
    let profile: Option<(Option<String>, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT sector, stage, country::text FROM profiles WHERE user_id = $1")
            .bind(founder_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();
    let Some((sector, stage, country)) = profile else { return };
    // "AI, Fintech, Blockchain" -> up to three sectors.
    let sectors: Vec<String> = sector
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("other"))
        .take(3)
        .collect();
    if sectors.is_empty() {
        return;
    }
    let types = founder_rounds(stage.as_deref());
    let country = country.map(|c| c.trim().to_string()).filter(|c| !c.is_empty());
    let tiers = place_tiers(state, vec![], country.as_deref()).await;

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
                    monid::run(state, "fundable", "/investors", search_body(&sector, p, &types, page, size), who).await
                else {
                    break 'places;
                };
                let found: Vec<Value> = out["data"]["investors"].as_array().cloned().unwrap_or_default();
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
                    if room == 0 || known.contains(&id) || text(&c["domain"]).is_none() {
                        continue;
                    }
                    save(state, owner, founder_id, id, c, who).await;
                    room -= 1;
                    saved_any = true;
                }
                if room == 0 {
                    break 'places;
                }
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

fn has_title(position: &str, titles: &[&str]) -> bool {
    let p = position.to_lowercase();
    titles.iter().any(|t| p.contains(t)) && !NOT_TEAM.iter().any(|t| p.contains(t))
}

/// The addresses to try at an investor firm, best first: its deal-flow
/// address, then the investment team (partners first at a small fund, the
/// principals, associates and analysts first at a bigger one), then its
/// general address. `listed` is the contact address Fundable has, if any.
fn investor_candidates(emails: &[Value], listed: Option<&str>, small_fund: bool) -> Vec<Candidate> {
    let conf = |e: &Value| e["confidence"].as_i64().unwrap_or(0);
    let mut sorted: Vec<&Value> = emails.iter().collect();
    sorted.sort_by_key(|e| -conf(e));
    let valid = |e: &Value| e["verification"]["status"].as_str() == Some("valid");
    let mut out: Vec<Candidate> = vec![];
    let mut push = |c: Candidate| {
        if !out.iter().any(|o| o.email == c.email) {
            out.push(c);
        }
    };
    let generic = |e: &&Value, list: &[&str]| {
        e["type"].as_str() != Some("personal") && text(&e["value"]).is_some_and(|v| list.contains(&local_part(&v).as_str()))
    };
    // 1. Deal-flow address.
    if let Some(l) = listed.filter(|l| DEAL_FLOW.contains(&local_part(l).as_str())) {
        push(Candidate { email: l.trim().to_lowercase(), who: None, valid: false });
    }
    for e in sorted.iter().filter(|e| generic(e, DEAL_FLOW)) {
        push(Candidate { email: text(&e["value"]).unwrap_or_default().to_lowercase(), who: None, valid: valid(e) });
    }
    // 2. The investment team.
    let people = |titles: &[&str]| -> Vec<&Value> {
        sorted
            .iter()
            .copied()
            .filter(|e| e["type"].as_str() == Some("personal"))
            .filter(|e| text(&e["position"]).is_some_and(|p| has_title(&p, titles)))
            .collect()
    };
    let (first, then) = if small_fund { (PARTNER_TITLES, TEAM_TITLES) } else { (TEAM_TITLES, PARTNER_TITLES) };
    for e in people(first).into_iter().chain(people(then)) {
        push(Candidate { email: text(&e["value"]).unwrap_or_default().to_lowercase(), who: person(e), valid: valid(e) });
    }
    // 3. The firm's general address.
    if let Some(l) = listed.filter(|l| ROLE_ADDRESSES.contains(&local_part(l).as_str())) {
        push(Candidate { email: l.trim().to_lowercase(), who: None, valid: false });
    }
    for e in sorted.iter().filter(|e| generic(e, ROLE_ADDRESSES)) {
        push(Candidate { email: text(&e["value"]).unwrap_or_default().to_lowercase(), who: None, valid: valid(e) });
    }
    out.retain(|c| crate::email_check::well_formed(&c.email));
    out
}

fn names(v: &Value, max: usize) -> Option<String> {
    let n: Vec<String> = v.as_array()?.iter().filter_map(|i| text(&i["name"])).take(max).collect();
    (!n.is_empty()).then(|| n.join(", "))
}

/// Saves one investor firm. One without a working address is kept
/// archived, so it is never paid for again.
async fn save(state: &AppState, owner: Uuid, founder_id: Uuid, id: Uuid, c: &Value, who: For<'_>) {
    let domain = text(&c["domain"]).unwrap_or_default();
    let listed = text(&c["contact_email"]);
    let small = c["num_employees"].as_str() == Some("1-10");
    let found =
        working_address(state, &domain, who, |emails| investor_candidates(emails, listed.as_deref(), small)).await;
    let email = found.as_ref().map(|f| f.email.clone());
    let notes = match found.as_ref().and_then(|f| f.who.as_deref()) {
        Some(w) => format!("Found by Kevin. Email: {w}"),
        None => "Found by Kevin".to_string(),
    };
    let suppressed = match &email {
        Some(e) => crate::routes::unsubscribe::is_suppressed(&state.db, e).await,
        None => false,
    };
    let name = text(&c["name"]).unwrap_or_else(|| "Investor".into());
    let r = sqlx::query(
        r#"INSERT INTO connector_network_contacts
              (connector_user_id, role, name, email, firm_or_company, linkedin_url, website,
               one_liner, sector_focus, stage_focus, geography, notes, is_archived, fundable_id, found_for)
           VALUES ($1, 'investor', $2, $3, $2, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
           ON CONFLICT DO NOTHING"#,
    )
    .bind(owner)
    .bind(&name)
    .bind(&email)
    .bind(text(&c["linkedin"]))
    .bind(text(&c["website"]).or_else(|| Some(format!("https://{domain}"))))
    .bind(text(&c["description"]).map(|d| short_description(&d, 300)))
    .bind(names(&c["top_industries"], 3))
    .bind(text(&c["investment_stage"]))
    .bind(names(&c["top_locations"], 3))
    .bind(&notes)
    .bind(email.is_none() || suppressed)
    .bind(id)
    .bind(founder_id)
    .execute(&state.db)
    .await;
    if let Err(e) = r {
        tracing::warn!("outside investor save {id}: {e}");
    } else {
        let how = match &found {
            Some(f) if f.who.is_some() => "saved, a person's address",
            Some(_) => "saved, firm address",
            None => "no working address, archived",
        };
        tracing::info!("outside investor {id} {name}: {how}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emails() -> Vec<Value> {
        vec![
            json!({"value": "info@fund.vc", "type": "generic", "confidence": 90}),
            json!({"value": "careers@fund.vc", "type": "generic", "confidence": 95}),
            json!({"value": "ann@fund.vc", "type": "personal", "confidence": 80, "first_name": "Ann", "position": "General Partner"}),
            json!({"value": "bo@fund.vc", "type": "personal", "confidence": 70, "first_name": "Bo", "position": "Investment Associate"}),
            json!({"value": "cy@fund.vc", "type": "personal", "confidence": 99, "position": "Head of Partnerships"}),
            json!({"value": "Deals@fund.vc", "type": "generic", "confidence": 60}),
        ]
    }

    #[test]
    fn deal_flow_first_then_team_then_firm() {
        let order = |c: Vec<Candidate>| c.into_iter().map(|c| c.email).collect::<Vec<_>>();
        assert_eq!(
            order(investor_candidates(&emails(), None, true)),
            vec!["deals@fund.vc", "ann@fund.vc", "bo@fund.vc", "info@fund.vc"]
        );
        // A bigger fund: the associate before the partner.
        assert_eq!(
            order(investor_candidates(&emails(), None, false)),
            vec!["deals@fund.vc", "bo@fund.vc", "ann@fund.vc", "info@fund.vc"]
        );
        // Fundable's listed pitch address comes first.
        assert_eq!(order(investor_candidates(&[], Some("Pitch@fund.vc"), true)), vec!["pitch@fund.vc"]);
        assert_eq!(investor_candidates(&emails(), None, true)[1].who.as_deref(), Some("Ann, General Partner"));
        assert!(!has_title("Fund Operations Associate", TEAM_TITLES));
        assert!(!has_title("Research Partner", PARTNER_TITLES));
        assert!(has_title("Senior Investment Manager", TEAM_TITLES));
    }

    #[test]
    fn searches_what_they_invested_in() {
        let b = search_body(&("industries", "fintech-e067".into()), &["africa".into()], &founder_rounds(Some("Pre-seed")), 0, 4);
        assert_eq!(b["company_investments"]["industries"][0], "fintech-e067");
        assert_eq!(b["company_investments"]["locations"][0], "africa");
        assert_eq!(b["company_investments"]["financing_types"], json!([{"type": "SEED", "pre": true}, {"type": "SEED"}]));
        assert!(founder_rounds(None).is_empty());
        assert_eq!(b["company_investments"]["min_matching_deals"], MIN_DEALS);
        assert_eq!(b["sort_by"], "matching_deals");
        assert_eq!(b["page_size"], 4);
        assert!(search_body(&("industries", "x".into()), &[], &[], 0, 1)["company_investments"].get("locations").is_none());
    }
}
