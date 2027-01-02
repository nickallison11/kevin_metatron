//! Match page (2026-12-12): a simple, Boardy-style card for one match that
//! Kevin links to on WhatsApp/Telegram. A link is for one person and one
//! match, so it opens without signing in. The match's owner can ask
//! for the intro or pass; the person an intro was requested from can accept
//! or decline. The web app itself is mostly settings now.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum_extra::{
    headers::{authorization::Bearer, Authorization},
    TypedHeader,
};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;
use uuid::Uuid;

use crate::company_checks::{self, Checks, Line, Who};
use crate::criteria::{self, few, money, stage_name, Criterion};
use crate::state::AppState;

/// How long a match link keeps working.
const LINK_DAYS: i64 = 30;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/:key", get(show))
        .route("/:key/act", post(act))
        // The same card inside the web app, for the signed-in user.
        .route("/:key/me", get(show_me))
        .route("/:key/me/act", post(act_me))
}

fn mac(state: &AppState, match_id: Uuid, viewer: Uuid, expires: i64) -> String {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&state.encryption_key).expect("hmac key");
    m.update(format!("match:{match_id}:{viewer}:{expires}").as_bytes());
    hex::encode(m.finalize().into_bytes())
}

/// Letters and digits in a short link's code: about 71 bits, since the code
/// alone opens the match.
const CODE_LEN: usize = 12;

fn new_code() -> String {
    use rand::{distributions::Alphanumeric, rngs::OsRng, Rng};
    OsRng.sample_iter(&Alphanumeric).take(CODE_LEN).map(char::from).collect()
}

fn is_code(key: &str) -> bool {
    key.len() == CODE_LEN && key.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The match page link for `viewer` (the match's owner, or the person an
/// intro was requested from).
pub(crate) async fn url(state: &AppState, match_id: Uuid, viewer: Uuid) -> String {
    urls(state, &[match_id], viewer).await.remove(&match_id).unwrap_or_else(|| signed_url(state, match_id, viewer))
}

/// The same for several matches at once.
pub(crate) async fn urls(state: &AppState, matches: &[Uuid], viewer: Uuid) -> HashMap<Uuid, String> {
    let codes = codes(state, matches, viewer).await.unwrap_or_else(|e| {
        tracing::warn!("match links for {viewer}: {e}");
        HashMap::new()
    });
    let base = state.frontend_url.trim_end_matches('/');
    matches
        .iter()
        .map(|id| (*id, codes.get(id).map_or_else(|| signed_url(state, *id, viewer), |c| format!("{base}/m/{c}"))))
        .collect()
}

/// A code is given out again for its first week, then replaced, so every
/// link works for three to four weeks and none past LINK_DAYS.
async fn codes(state: &AppState, matches: &[Uuid], viewer: Uuid) -> Result<HashMap<Uuid, String>, sqlx::Error> {
    if matches.is_empty() {
        return Ok(HashMap::new());
    }
    let mut codes: HashMap<Uuid, String> = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT match_id, code FROM match_links
          WHERE viewer_id = $1 AND match_id = ANY($2) AND expires_at > NOW() + make_interval(days => $3)",
    )
    .bind(viewer)
    .bind(matches)
    .bind(LINK_DAYS as i32 - 7)
    .fetch_all(&state.db)
    .await?
    .into_iter()
    .collect();
    let new: Vec<(Uuid, String)> = matches.iter().filter(|id| !codes.contains_key(id)).map(|id| (*id, new_code())).collect();
    if new.is_empty() {
        return Ok(codes);
    }
    let (ids, fresh): (Vec<Uuid>, Vec<String>) = new.iter().cloned().unzip();
    sqlx::query("DELETE FROM match_links WHERE expires_at < NOW()").execute(&state.db).await?;
    sqlx::query(
        "INSERT INTO match_links (code, match_id, viewer_id, expires_at)
         SELECT n.code, n.match_id, $3, NOW() + make_interval(days => $4) FROM UNNEST($1::uuid[], $2::text[]) AS n(match_id, code)",
    )
    .bind(&ids)
    .bind(&fresh)
    .bind(viewer)
    .bind(LINK_DAYS as i32)
    .execute(&state.db)
    .await?;
    codes.extend(new);
    Ok(codes)
}

/// The long link, signed instead of stored: links sent before 2026-12-24, and
/// when a short one can't be saved.
fn signed_url(state: &AppState, match_id: Uuid, viewer: Uuid) -> String {
    let expires = (chrono::Utc::now() + chrono::Duration::days(LINK_DAYS)).timestamp();
    format!(
        "{}/m/{match_id}?v={viewer}&t={expires}.{}",
        state.frontend_url.trim_end_matches('/'),
        mac(state, match_id, viewer, expires)
    )
}

/// The part after /m/ in the first match link in a text: a code, or a match ID.
pub(crate) fn key_in(text: &str) -> Option<&str> {
    let after = text.split("/m/").nth(1)?;
    let end = after.find(|c: char| !c.is_ascii_alphanumeric() && c != '-').unwrap_or(after.len());
    let key = &after[..end];
    (is_code(key) || Uuid::parse_str(key).is_ok()).then_some(key)
}

/// Short links without anything after the code. Kevin added a made-up
/// "?v=…&t=…" to them, copying older links in the conversation (2026-12-24).
pub(crate) fn tidy_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("/m/") {
        let (before, after) = rest.split_at(at + 3);
        out.push_str(before);
        rest = after;
        let end = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
        if !is_code(&rest[..end]) || !rest[end..].starts_with('?') {
            continue;
        }
        let (code, tail) = rest.split_at(end);
        out.push_str(code);
        let stop = tail.find(|c: char| !c.is_ascii_alphanumeric() && !"?&=%.-_".contains(c)).unwrap_or(tail.len());
        // "…?" or "….": the sentence's own full stop or question mark stays.
        let extra = tail[..stop].trim_end_matches(['.', '?']);
        rest = &tail[extra.len()..];
    }
    out.push_str(rest);
    out
}

/// The match and the viewer a short link was made for.
async fn by_code(state: &AppState, code: &str) -> Result<(Uuid, Uuid), (StatusCode, String)> {
    if !is_code(code) {
        return Err(bad_link());
    }
    sqlx::query_as("SELECT match_id, viewer_id FROM match_links WHERE code = $1 AND expires_at > NOW()")
        .bind(code)
        .fetch_optional(&state.db)
        .await
        .map_err(internal)?
        .ok_or_else(bad_link)
}

/// The match a link's key stands for. Says nothing about who may see it.
pub(crate) async fn match_of(state: &AppState, key: &str) -> Result<Uuid, (StatusCode, String)> {
    match Uuid::parse_str(key) {
        Ok(id) => Ok(id),
        Err(_) => by_code(state, key).await.map(|(id, _)| id),
    }
}

/// A person looking at a match.
struct Signed {
    v: Uuid,
}

/// The signature on a long link; empty on a short one.
#[derive(Deserialize)]
struct Signature {
    #[serde(default)]
    v: String,
    #[serde(default)]
    t: String,
}

fn bad_link() -> (StatusCode, String) {
    (StatusCode::FORBIDDEN, "This link has expired or isn't valid. Ask Kevin for a new one.".to_string())
}

/// The match and viewer of a link opened without signing in.
async fn open(state: &AppState, key: &str, s: &Signature) -> Result<(Uuid, Uuid), (StatusCode, String)> {
    let Ok(match_id) = Uuid::parse_str(key) else {
        return by_code(state, key).await;
    };
    let viewer = Uuid::parse_str(&s.v).map_err(|_| bad_link())?;
    verify(state, match_id, viewer, &s.t)?;
    Ok((match_id, viewer))
}

fn verify(state: &AppState, match_id: Uuid, viewer: Uuid, t: &str) -> Result<(), (StatusCode, String)> {
    let (exp, sig) = t.split_once('.').ok_or_else(bad_link)?;
    let expires: i64 = exp.parse().map_err(|_| bad_link())?;
    if expires < chrono::Utc::now().timestamp() {
        return Err(bad_link());
    }
    let expected = mac(state, match_id, viewer, expires);
    let same = expected.len() == sig.len()
        && expected.bytes().zip(sig.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0;
    if same { Ok(()) } else { Err(bad_link()) }
}

fn internal<E: std::fmt::Display>(e: E) -> (StatusCode, String) {
    tracing::error!("match page: {e}");
    (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong.".to_string())
}

#[derive(sqlx::FromRow)]
struct MatchRow {
    for_user_id: Uuid,
    matched_user_id: Option<Uuid>,
    contact_id: Option<Uuid>,
    criteria: Option<sqlx::types::Json<Vec<Criterion>>>,
    score: i32,
    reasoning: Option<String>,
    intro_reasoning: Option<String>,
    intro_requested_at: Option<chrono::DateTime<chrono::Utc>>,
    intro_accepted_at: Option<chrono::DateTime<chrono::Utc>>,
    intro_passed_at: Option<chrono::DateTime<chrono::Utc>>,
    owner_passed_at: Option<chrono::DateTime<chrono::Utc>>,
    display_name: Option<String>,
    display_one_liner: Option<String>,
    display_sector: Option<String>,
    display_stage: Option<String>,
    display_country: Option<String>,
    match_type: String,
}

async fn load_match(state: &AppState, match_id: Uuid) -> Result<MatchRow, (StatusCode, String)> {
    sqlx::query_as(
        r#"SELECT for_user_id, matched_user_id, contact_id, criteria, score, reasoning, intro_reasoning,
                  intro_requested_at, intro_accepted_at, intro_passed_at, owner_passed_at,
                  display_name, display_one_liner, display_sector, display_stage, display_country,
                  match_type
             FROM kevin_matches WHERE id = $1"#,
    )
    .bind(match_id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?
    .ok_or((StatusCode::NOT_FOUND, "This match no longer exists.".to_string()))
}

/// Who is looking: the match's owner, or the person an intro was asked from.
#[derive(PartialEq, Clone, Copy)]
enum Side {
    Owner,
    Recipient,
}

fn side(m: &MatchRow, viewer: Uuid) -> Result<Side, (StatusCode, String)> {
    if m.for_user_id == viewer {
        Ok(Side::Owner)
    } else if m.matched_user_id == Some(viewer) && m.intro_requested_at.is_some() {
        Ok(Side::Recipient)
    } else {
        Err((StatusCode::FORBIDDEN, "This link isn't for this match.".to_string()))
    }
}

/// The person or company shown on the card.
#[derive(Serialize, Default)]
struct Card {
    kind: String, // "startup" | "investor"
    name: String,
    person: Option<String>,
    headline: Option<String>,
    location: Option<String>,
    logo_url: Option<String>,
    website: Option<String>,
    linkedin_url: Option<String>,
    /// Short facts shown in one line under the name (stage, sector).
    tags: Vec<String>,
    details: Vec<String>,
    /// Angel Score (startup) or Investor Score (investor).
    score: Option<i32>,
    /// Key figures on the card: ("Seed", "stage").
    facts: Vec<(String, String)>,
    /// From LinkedIn (via a data provider): the person behind the card.
    person_headline: Option<String>,
    person_photo: Option<String>,
    /// Past roles, "Founder, Phoenix Eleven Capital (2019–2024)".
    career: Vec<String>,
}

/// LinkedIn data fills gaps; what the user typed on metatron always wins.
fn add_linkedin(card: &mut Card, e: &crate::linkedin::Enrichment) {
    if let Some(c) = &e.company {
        if card.logo_url.is_none() {
            card.logo_url = c.logo.clone();
        }
        if card.website.is_none() {
            card.website = c.website.clone();
        }
        if card.location.is_none() {
            card.location = c.hq.clone();
        }
        if card.kind == "startup" {
            if let Some(y) = c.founded {
                card.facts.push((y.to_string(), "founded".into()));
            }
            if let Some(size) = &c.size {
                card.facts.push((size.replace(" employees", ""), "team".into()));
            }
        }
    }
    if let Some(p) = &e.person {
        if card.person.is_none() {
            card.person = p.name.clone().map(|n| if card.kind == "startup" { format!("Founder: {n}") } else { n });
        }
        card.person_headline = p.headline.clone();
        card.person_photo = p.photo.clone();
        card.career = p
            .roles
            .iter()
            .filter(|r| r.to.is_some())
            .take(3)
            .map(|r| format!("{}, {}{}", r.title, r.company, crate::linkedin::years(r)))
            .collect();
        if card.kind == "investor" {
            if card.logo_url.is_none() {
                card.logo_url = p.photo.clone();
            }
            if card.location.is_none() {
                card.location = p.location.clone();
            }
        }
    }
}

#[derive(sqlx::FromRow)]
struct Person {
    role: String,
    first_name: Option<String>,
    last_name: Option<String>,
    logo_url: Option<String>,
    linkedin_url: Option<String>,
    /// The user's own headline (wins over LinkedIn's).
    own_headline: Option<String>,
    // startup
    company_name: Option<String>,
    one_liner: Option<String>,
    stage: Option<String>,
    sector: Option<String>,
    p_country: Option<String>,
    p_website: Option<String>,
    company_linkedin_url: Option<String>,
    pitch_deck_url: Option<String>,
    // investor
    firm_name: Option<String>,
    bio: Option<String>,
    investment_thesis: Option<String>,
    sectors: Option<Vec<String>>,
    stages: Option<Vec<String>>,
    ticket_size_min: Option<i64>,
    ticket_size_max: Option<i64>,
    geographies: Option<Vec<String>>,
    is_accredited: Option<bool>,
    i_countries: Option<Vec<String>>,
    i_website: Option<String>,
}

async fn load_person(state: &AppState, user_id: Uuid) -> Result<Option<Person>, (StatusCode, String)> {
    sqlx::query_as(
        r#"SELECT u.role::text AS role, u.first_name, u.last_name, COALESCE(u.icon_url, u.logo_url) AS logo_url, u.linkedin_url, u.headline AS own_headline,
                  p.company_name, p.one_liner, p.stage, p.sector, p.country AS p_country,
                  p.website AS p_website, p.company_linkedin_url, p.pitch_deck_url,
                  ip.firm_name, ip.bio, ip.investment_thesis, ip.sectors, ip.stages,
                  ip.ticket_size_min, ip.ticket_size_max, ip.geographies, ip.is_accredited, ip.countries AS i_countries, ip.website AS i_website
             FROM users u
             LEFT JOIN profiles p ON p.user_id = u.id
             LEFT JOIN investor_profiles ip ON ip.user_id = u.id
            WHERE u.id = $1 AND NOT COALESCE(u.is_suspended, false)"#,
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)
}

/// Stored numbers are often digits only ("27732611189"): show them as "+27732611189".
fn international(p: &str) -> String {
    let p = p.trim();
    if p.starts_with(|c: char| c.is_ascii_digit()) && !p.starts_with('0') {
        format!("+{p}")
    } else {
        p.to_string()
    }
}

/// Cuts text at a word boundary, adding "…" when it was longer.
fn short(t: &str, max: usize) -> String {
    if t.chars().count() <= max {
        return t.to_string();
    }
    let cut: String = t.chars().take(max).collect();
    let end = cut.rfind(' ').unwrap_or(cut.len());
    format!("{}…", cut[..end].trim_end_matches([',', '.', ';', ':']))
}

fn clean(s: &Option<String>) -> Option<String> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// "Sectors: Fintech, SaaS +3", or nothing when they gave none.
fn listed(label: &str, v: &[String]) -> Option<String> {
    (!v.is_empty()).then(|| format!("{label}: {}", few(v, 3)))
}

/// What an investor says they look for, leaving out what their own website
/// already confirms. The same for one from our list, in the list's words.
fn investor_says(c: &Checks, sectors: &[String], stages: &[String], places: &[String], cheque: Option<String>) -> Vec<String> {
    let sectors: Vec<String> = sectors.iter().flat_map(|t| criteria::items(t)).collect();
    let stages: Vec<String> = stages.iter().flat_map(|t| criteria::items(t)).map(|s| stage_name(&s)).collect();
    [
        ("sector", listed("Sectors", &sectors)),
        ("stage", listed("Stages", &stages)),
        ("region", listed("Where they invest", &criteria::places(places))),
        ("cheque", cheque.map(|t| format!("Cheques: {t}"))),
    ]
    .into_iter()
    .filter(|(kind, _)| !c.has(kind))
    .filter_map(|(_, t)| t)
    .collect()
}

/// Only their word: what the other side told us, or what our list says.
async fn says(state: &AppState, m: &MatchRow, other: Option<&Person>, who: Who, c: &Checks) -> Vec<Line> {
    let plain = |text: String| Line { text, source: None, url: None };
    let texts: Vec<String> = match (other, who) {
        (Some(p), _) if p.role == "INVESTOR" => {
            let v = |x: &Option<Vec<String>>| x.clone().unwrap_or_default();
            let mut t = investor_says(c, &v(&p.sectors), &v(&p.stages), &v(&p.geographies), criteria::cheque(p.ticket_size_min, p.ticket_size_max, "$"));
            if p.is_accredited == Some(true) {
                t.push("Accredited investor".into());
            }
            t
        }
        (Some(_), Who::User(id)) => {
            let pitch: Option<(Option<String>, Option<String>)> =
                sqlx::query_as("SELECT traction, funding_ask FROM pitches WHERE created_by = $1 ORDER BY updated_at DESC NULLS LAST LIMIT 1")
                    .bind(id)
                    .fetch_optional(&state.db)
                    .await
                    .ok()
                    .flatten();
            let (traction, ask) = pitch.unwrap_or_default();
            let on_card = m.criteria.as_ref().is_some_and(|l| l.0.iter().any(|x| x.key == "cheque"));
            let ask = ask.as_deref().filter(|_| !on_card).and_then(criteria::raise).map(|(_, t)| format!("Raising {t}"));
            [clean(&traction).map(|t| short(t.lines().next().unwrap_or_default(), 140)), ask].into_iter().flatten().collect()
        }
        (_, Who::Contact(id)) if m.match_type != "investor_founder" => {
            let row: Option<(Option<String>, Option<String>, Option<String>, Option<String>)> =
                sqlx::query_as("SELECT sector_focus, stage_focus, geography, ticket_size FROM connector_network_contacts WHERE id = $1")
                    .bind(id)
                    .fetch_optional(&state.db)
                    .await
                    .ok()
                    .flatten();
            let (sectors, stages, places, size) = row.unwrap_or_default();
            let (min, max) = size.as_deref().map(criteria::cheques).unwrap_or_default();
            let v = |x: Option<String>| x.into_iter().collect::<Vec<_>>();
            investor_says(c, &v(sectors), &v(stages), &v(places), criteria::cheque(min, max, size.as_deref().map_or("$", criteria::sign)))
        }
        _ => [clean(&m.display_sector).map(|s| format!("Sector: {s}")), clean(&m.display_stage).map(|s| format!("Last round: {s}"))]
            .into_iter()
            .flatten()
            .collect(),
    };
    // A number on their own website is still only their word.
    texts.into_iter().map(plain).chain(c.claims.iter().map(Line::from)).collect()
}

fn card_for(p: &Person) -> Card {
    let person = match (clean(&p.first_name), clean(&p.last_name)) {
        (Some(f), Some(l)) => Some(format!("{f} {l}")),
        (Some(f), None) => Some(f),
        _ => None,
    };
    if p.role == "INVESTOR" {
        let mut details = Vec::new();
        if let Some(s) = p.sectors.as_ref().filter(|s| !s.is_empty()) {
            details.push(format!("Sectors: {}", s.join(", ")));
        }
        if let Some(s) = p.stages.as_ref().filter(|s| !s.is_empty()) {
            details.push(format!("Stages: {}", s.join(", ")));
        }
        let mut facts = Vec::new();
        match (p.ticket_size_min, p.ticket_size_max) {
            (Some(a), Some(b)) if b > 0 => {
                details.push(format!("Cheque size: {} to {}", money(a), money(b)));
                facts.push((format!("{}–{}", money(a), money(b)), "cheque".to_string()));
            }
            (Some(a), None) if a > 0 => {
                details.push(format!("Cheque size: from {}", money(a)));
                facts.push((format!("{}+", money(a)), "cheque".to_string()));
            }
            _ => {}
        }
        if let Some(st) = p.stages.as_ref().filter(|s| !s.is_empty()) {
            let label = if st.len() == 1 { "stage" } else { "stages" };
            facts.push((st.iter().map(|s| stage_name(s)).collect::<Vec<_>>().join(", "), label.to_string()));
        }
        let based = crate::countries::names(p.i_countries.as_deref().unwrap_or_default());
        if let Some(c) = based.clone() {
            facts.push((c, "based in".to_string()));
        }
        Card {
            kind: "investor".into(),
            name: clean(&p.firm_name).or_else(|| person.clone()).unwrap_or_else(|| "Investor".into()),
            // Their thesis is the investor's one-liner, kept to two lines or so.
            headline: clean(&p.investment_thesis).or_else(|| clean(&p.bio)).map(|t| short(&t, 220)),
            person,
            location: based,
            logo_url: clean(&p.logo_url),
            website: clean(&p.i_website),
            linkedin_url: clean(&p.linkedin_url),
            details,
            facts,
            ..Default::default()
        }
    } else {
        let cap = |s: String| {
            let mut c = s.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        };
        let tags: Vec<String> = [clean(&p.stage).map(cap), clean(&p.sector)].into_iter().flatten().collect();
        let facts: Vec<(String, String)> = [
            clean(&p.stage).map(|s| (cap(s), "stage".to_string())),
            clean(&p.p_country).map(|c| (c, "country".to_string())),
        ]
        .into_iter()
        .flatten()
        .collect();
        Card {
            kind: "startup".into(),
            name: clean(&p.company_name).unwrap_or_else(|| "Startup".into()),
            headline: clean(&p.one_liner),
            person: person.map(|n| format!("Founder: {n}")),
            location: clean(&p.p_country),
            logo_url: clean(&p.logo_url),
            website: clean(&p.p_website),
            linkedin_url: clean(&p.company_linkedin_url).or_else(|| clean(&p.linkedin_url)),
            tags,
            facts,
            ..Default::default()
        }
    }
}

/// GET /match-page/:key — a short link's code, or a match ID with ?v=&t=: the card, why it fits, and what the
/// viewer can do.
async fn show(
    State(state): State<Arc<AppState>>,
    Path(key): Path<String>,
    Query(s): Query<Signature>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let (match_id, viewer) = open(&state, &key, &s).await?;
    view(&state, match_id, viewer).await.map(Json)
}

/// GET /match-page/:key/me — the card for the signed-in user.
async fn show_me(
    State(state): State<Arc<AppState>>,
    Path(key): Path<String>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let user = crate::identity::require_user(&state, bearer.token()).await?;
    let match_id = match_of(&state, &key).await?;
    view(&state, match_id, user.id).await.map(Json)
}

async fn view(state: &Arc<AppState>, match_id: Uuid, viewer: Uuid) -> Result<Value, (StatusCode, String)> {
    let state = state.clone();
    let s = Signed { v: viewer };
    let m = load_match(&state, match_id).await?;
    let side = side(&m, s.v)?;
    let other = match side {
        Side::Owner => m.matched_user_id,
        Side::Recipient => Some(m.for_user_id),
    };

    let mut deck_url = None;
    let person = match other {
        Some(uid) => Some(
            load_person(&state, uid)
                .await?
                .ok_or((StatusCode::NOT_FOUND, "This account is no longer available.".to_string()))?,
        ),
        None => None,
    };
    let card = match other.zip(person.as_ref()) {
        Some((uid, p)) => {
            let mut card = card_for(p);
            let linkedin = crate::linkedin::load(&state, uid).await;
            if let Some(e) = &linkedin {
                add_linkedin(&mut card, e);
            }
            if let Some(h) = clean(&p.own_headline) {
                card.person_headline = Some(h);
            }
            crate::linkedin::spawn_refresh(state.clone(), uid);
            card.score = if p.role == "STARTUP" {
                sqlx::query_scalar("SELECT score FROM startup_scores WHERE founder_user_id = $1")
                    .bind(uid)
                    .fetch_optional(&state.db)
                    .await
                    .ok()
                    .flatten()
            } else {
                crate::investor_score::for_user(&state.db, uid).await.map(|x| x.score)
            };
            if p.role == "STARTUP" {
                if let Some(url) = clean(&p.pitch_deck_url) {
                    let can: bool = sqlx::query_scalar("SELECT can_view_deck($1, $2)")
                        .bind(s.v)
                        .bind(uid)
                        .fetch_one(&state.db)
                        .await
                        .unwrap_or(false);
                    if can {
                        deck_url = Some(crate::deck_store::signed_url(&state, &url, chrono::Duration::days(1)));
                    }
                }
            }
            card
        }
        // Someone outside metatron (an imported investor, or a startup Kevin
        // found): only what the match stored.
        None if m.match_type == "investor_founder" => Card {
            kind: "startup".into(),
            name: clean(&m.display_name).unwrap_or_else(|| "Startup".into()),
            headline: clean(&m.display_one_liner),
            location: clean(&m.display_country),
            details: [clean(&m.display_sector).map(|s| format!("Sector: {s}")), clean(&m.display_stage).map(|s| format!("Last round: {s}"))]
                .into_iter()
                .flatten()
                .collect(),
            ..Default::default()
        },
        None => Card {
            kind: "investor".into(),
            name: clean(&m.display_name).unwrap_or_else(|| "Investor".into()),
            headline: clean(&m.display_one_liner),
            location: clean(&m.display_country),
            details: [clean(&m.display_sector).map(|s| format!("Sectors: {s}")), clean(&m.display_stage).map(|s| format!("Stages: {s}"))]
                .into_iter()
                .flatten()
                .collect(),
            ..Default::default()
        },
    };

    let own = m.match_type == crate::routes::reach_out::OWN_CONTACT;
    let investor_reads = card.kind == "startup";
    let met = m.criteria.as_ref().map(|c| c.0.as_slice());
    let checks = match other.map(Who::User).or(m.contact_id.map(Who::Contact)) {
        Some(who) => {
            company_checks::spawn(state.clone(), vec![who]);
            let known = company_checks::load(&state.db, who).await;
            let (c, at) = known.map(|k| (k.checks, k.checked_at)).unwrap_or_default();
            let wanted: Vec<String> = met.unwrap_or_default().iter().filter(|x| x.key == "sector").flat_map(|x| [x.investor.clone(), x.startup.clone()]).collect();
            json!({
                "checked": c.lines(&wanted),
                "says_label": if other.is_none() { "Listed as" } else if investor_reads { "Founder says" } else { "Investor says" },
                "says": says(&state, &m, person.as_ref(), who, &c).await,
                "checked_at": at,
            })
        }
        None => Value::Null,
    };
    let why = match side {
        Side::Owner if own => clean(&m.intro_reasoning),
        Side::Owner => clean(&m.reasoning),
        Side::Recipient => clean(&m.intro_reasoning).or_else(|| clean(&m.reasoning)),
    };
    let status = if m.intro_accepted_at.is_some() {
        "accepted"
    } else if m.intro_passed_at.is_some() {
        "declined"
    } else if m.owner_passed_at.is_some() {
        "passed"
    } else if m.intro_requested_at.is_some() {
        "requested"
    } else {
        "open"
    };
    let actions: Vec<&str> = match (side, status) {
        (Side::Owner, "open") => vec!["intro", "pass"],
        (Side::Recipient, "requested") => vec!["accept", "decline"],
        _ => vec![],
    };
    let viewer_row: Option<(Option<String>, String)> = sqlx::query_as("SELECT first_name, role::text FROM users WHERE id = $1")
        .bind(s.v)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();
    let (viewer_name, viewer_role) = viewer_row.map_or((None, None), |(n, r)| (n, Some(r)));

    // Once the intro is accepted, both sides see how to reach each other
    // (the same details Kevin sends on accept).
    let contact = match (status, other) {
        ("accepted", Some(uid)) => sqlx::query_as::<_, (String, Option<String>)>(
            "SELECT email, NULLIF(TRIM(COALESCE(shared_phone, phone_number)), '') FROM users WHERE id = $1",
        )
        .bind(uid)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten()
        .map(|(email, phone)| json!({ "email": email, "phone": phone.map(|p| international(&p)) })),
        _ => None,
    };

    Ok(json!({
        // For the apps, which may have opened it by a short link.
        "id": match_id,
        "viewer_name": viewer_name,
        "viewer_role": viewer_role,
        "other_user_id": other,
        "side": if side == Side::Owner { "owner" } else { "recipient" },
        "card": card,
        // Someone from the owner's own list: a message, not a scored match.
        "score": (!own).then_some(m.score),
        "own_contact": own,
        "criteria": criteria::view(met, investor_reads),
        "checks": checks,
        "why": why,
        "deck_url": deck_url,
        "status": status,
        "actions": actions,
        "contact": contact,
    }))
}

#[derive(Deserialize)]
struct Act {
    action: String,
    reason: Option<String>,
}

/// POST /match-page/:key/act {action: intro|pass|accept|decline, reason?}
async fn act(
    State(state): State<Arc<AppState>>,
    Path(key): Path<String>,
    Query(s): Query<Signature>,
    Json(body): Json<Act>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let (match_id, viewer) = open(&state, &key, &s).await?;
    do_act(&state, match_id, viewer, body).await.map(Json)
}

/// POST /match-page/:key/me/act — the same actions, signed in.
async fn act_me(
    State(state): State<Arc<AppState>>,
    Path(key): Path<String>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<Act>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let user = crate::identity::require_user(&state, bearer.token()).await?;
    let match_id = match_of(&state, &key).await?;
    do_act(&state, match_id, user.id, body).await.map(Json)
}

async fn do_act(state: &Arc<AppState>, match_id: Uuid, viewer: Uuid, body: Act) -> Result<Value, (StatusCode, String)> {
    let state = state.clone();
    let s = Signed { v: viewer };
    let m = load_match(&state, match_id).await?;
    let side = side(&m, s.v)?;
    let reason = body.reason.as_deref().map(str::trim).filter(|r| !r.is_empty()).map(str::to_string);
    // Passing or declining with a reason teaches matching what to avoid.
    let note = |what: &str| {
        let r = reason.clone();
        let detail = match &r {
            Some(r) => format!("{what} (from the match page). What was missing: {r}"),
            None => format!("{what} (from the match page)."),
        };
        // The page's chips, as matching's reason codes.
        let code = match r.as_deref() {
            Some("Sector") => Some("sector"),
            Some("Stage") => Some("too_early"),
            Some("Cheque size") => Some("ticket_size"),
            Some("Region") => Some("geography"),
            Some("Traction") => Some("traction"),
            Some("Not now") => Some("not_now"),
            Some(_) => Some("other"),
            None => None,
        };
        json!({
            "kind": "intro_outcome",
            "detail": detail,
            "outcome": "passed",
            "reason": code,
            // record() finds the other side, also when they aren't a member.
            "about_user_id": match_id.to_string(),
        })
    };

    match (side, body.action.as_str()) {
        (Side::Owner, "intro") => {
            let role: String = sqlx::query_scalar("SELECT role::text FROM users WHERE id = $1")
                .bind(s.v)
                .fetch_one(&state.db)
                .await
                .map_err(internal)?;
            crate::routes::kevin_matches::request_intro_for(&state, s.v, &role, match_id).await?;
            Ok(json!({ "status": "requested" }))
        }
        (Side::Owner, "pass") => {
            sqlx::query("UPDATE kevin_matches SET owner_passed_at = NOW() WHERE id = $1")
                .bind(match_id)
                .execute(&state.db)
                .await
                .map_err(internal)?;
            let name = clean(&m.display_name).unwrap_or_else(|| "this match".into());
            let saved = crate::routes::kevin_feedback::record(&state, s.v, &note(&format!("Passed on {name}"))).await;
            if saved != "Saved." {
                tracing::warn!("match page: pass reason for {match_id}: {saved}");
            }
            Ok(json!({ "status": "passed" }))
        }
        (Side::Recipient, "accept" | "decline") => {
            let accept = body.action == "accept";
            crate::routes::kevin_matches::answer_intro_request(&state, s.v, match_id, accept).await?;
            if !accept {
                crate::routes::kevin_feedback::record(&state, s.v, &note("Declined an intro request")).await;
            }
            Ok(json!({ "status": if accept { "accepted" } else { "declined" } }))
        }
        _ => Err((StatusCode::BAD_REQUEST, "That isn't possible for this match any more.".to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::{international, money, stage_name, Checks};

    #[test]
    fn link_codes() {
        let (a, b) = (super::new_code(), super::new_code());
        assert!(super::is_code(&a) && super::is_code(&b) && a != b);
        assert!(!super::is_code("short") && !super::is_code("Ab3dE5gH7jK-") && !super::is_code("ééééééabcdef"));
    }

    #[test]
    fn finds_the_link_in_a_text() {
        use super::key_in;
        let id = "8b1b9a02-1111-4222-8333-444455556666";
        assert_eq!(key_in("Accept: https://kevin.metatron.id/m/Ab3dE5gH7jK9"), Some("Ab3dE5gH7jK9"));
        assert_eq!(key_in("(https://kevin.metatron.id/m/Ab3dE5gH7jK9). Bye"), Some("Ab3dE5gH7jK9"));
        assert_eq!(key_in(&format!("https://kevin.metatron.id/m/{id}?v=1&t=2.3")), Some(id));
        assert_eq!(key_in("see /m/short"), None);
        assert_eq!(key_in("see /m/ééééééééééééééééééééééé"), None);
        assert_eq!(key_in("nothing here"), None);
    }

    // Regression: Kevin put an old link's signature after a short code.
    #[test]
    fn nothing_after_a_short_code() {
        use super::tidy_links;
        let l = "https://kevin.metatron.id/m/Ab3dE5gH7jK9";
        let tail = "?v=79b628c4-917f-46da-99ac-cbf28b478797&t=1800717249.e8d8f0";
        assert_eq!(tidy_links(&format!("A ({l}{tail}) é, B {l}{tail}. C: {l}{tail}")), format!("A ({l}) é, B {l}. C: {l}"));
        for same in [
            format!("Have you seen {l}? Yes."),
            format!("{l}\n{l}"),
            // A long link needs its signature.
            format!("https://kevin.metatron.id/m/8b1b9a02-1111-4222-8333-444455556666{tail}"),
            "see /m/ or /m/é?".to_string(),
        ] {
            assert_eq!(tidy_links(&same), same);
        }
    }

    #[test]
    fn a_checked_fact_is_not_also_a_claim() {
        let v = |s: &str| vec![s.to_string()];
        let all = super::investor_says(&Checks::default(), &v("Fintech, SaaS, AI, Health"), &v("pre-seed"), &v("Kenya"), Some("$50K–$250K".into()));
        assert_eq!(all, ["Sectors: Fintech, SaaS, AI +1", "Stages: Pre-seed", "Where they invest: Kenya", "Cheques: $50K–$250K"]);
        let fact = crate::company_checks::Fact { kind: "stage".into(), text: String::new(), values: vec![], source: "Website".into(), url: None, quote: None };
        let c = Checks { checked: vec![fact], ..Default::default() };
        assert_eq!(super::investor_says(&c, &[], &v("Seed"), &[], None), Vec::<String>::new());
    }

    #[test]
    fn stage_names() {
        assert_eq!(stage_name("pre-seed"), "Pre-seed");
        assert_eq!(stage_name("series-a"), "Series A");
        assert_eq!(stage_name("Seed"), "Seed");
    }

    #[test]
    fn cheque_sizes() {
        assert_eq!(money(1_000_000), "$1M");
        assert_eq!(international("27732611189"), "+27732611189");
        assert_eq!(international("+43 660 1234"), "+43 660 1234");
        assert_eq!(international("0821234567"), "0821234567");
        assert_eq!(money(2_500_000), "$2.5M");
        assert_eq!(money(250_000), "$250K");
    }

    #[test]
    fn short_text() {
        assert_eq!(super::short("We back founders", 50), "We back founders");
        assert_eq!(super::short("We back early founders in Africa", 20), "We back early…");
    }
}
