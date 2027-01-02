//! The dashboard's "Next step from Kevin": the one most useful thing to do
//! now, for the website and both apps. Fixed rules, no AI.

use std::sync::Arc;

use axum::{extract::State, http::StatusCode, routing::get, Json, Router};
use axum_extra::{
    headers::{authorization::Bearer, Authorization},
    TypedHeader,
};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use super::kevin_matches::{self, OUTSIDE_STARTUP_MIN_FIT};
use crate::criteria::Gap;
use crate::identity::require_user;
use crate::state::AppState;

pub fn router() -> Router<Arc<AppState>> {
    Router::new().route("/", get(get_next_step))
}

#[derive(Serialize, Debug, PartialEq)]
pub struct NextStep {
    /// reply | deck | pitch | profile | outcome | intro | score | waiting | done
    kind: &'static str,
    title: String,
    detail: Option<String>,
    action: Option<Action>,
    /// How far the founder's deck and pitch are.
    status: Vec<Status>,
}

/// Where the button goes: match (value = match id), edit (value = part of the
/// profile), kevin (value = start of a message to him), profile or matches.
#[derive(Serialize, Debug, PartialEq)]
struct Action {
    to: &'static str,
    value: Option<String>,
    label: &'static str,
}

#[derive(Serialize, Debug, PartialEq)]
struct Status {
    text: String,
    ok: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Deck {
    None,
    /// Uploaded a moment ago.
    Reading,
    /// There, but Kevin has no text from it.
    Unread,
    Read,
}

/// Everything the choice depends on.
struct Facts {
    founder: bool,
    /// Match id and name of the newest unanswered request.
    request: Option<(Uuid, Option<String>)>,
    deck: Deck,
    /// Parts of the profile still to fill in, most important first.
    missing: Vec<Part>,
    /// Pitch sections filled in (founders).
    pitch_done: usize,
    /// Someone they were introduced to, with no outcome told yet.
    met: Option<String>,
    /// Best match without an intro request: id, name, criteria met.
    pick: Option<(Uuid, String, Option<String>)>,
    /// Lowest area of the Angel Score, when it's worth working on: name,
    /// points, and the most there are.
    weak: Option<(&'static str, i32, i32)>,
    waiting: usize,
    has_matches: bool,
}

struct Part {
    kind: &'static str,
    key: &'static str,
    title: &'static str,
    detail: Option<&'static str>,
}

/// What Kevin needs before he matches anyone (match_criteria.rs), first.
fn gap_part(founder: bool, gap: Gap) -> Part {
    let (kind, key, title) = match (founder, gap) {
        (true, Gap::Sector) => ("profile", "company", "Add your sector"),
        (true, Gap::Stage) => ("profile", "company", "Add your stage"),
        (true, Gap::Region) => ("profile", "company", "Add your country"),
        (true, Gap::Money) => ("pitch", "raise", "Add how much you're raising"),
        (false, Gap::Sector) => ("profile", "focus", "Choose your sectors"),
        (false, Gap::Stage) => ("profile", "focus", "Choose your stages"),
        (false, Gap::Region) => ("profile", "focus", "Add where you invest"),
        (false, Gap::Money) => ("profile", "focus", "Add your cheque size"),
    };
    Part { kind, key, title, detail: Some("Kevin needs this to find your matches.") }
}

/// Pitch sections as on the Startup Profile page (`lib/pitchSections.ts`).
const SECTIONS: [(&str, &str, &[&str]); 7] = [
    ("overview", "Add your overview", &["description"]),
    ("problem", "Add your problem & solution", &["problem", "solution", "competitors"]),
    ("market", "Add your market & model", &["market_size", "why_now", "business_model"]),
    ("traction", "Add your traction", &["traction", "progress"]),
    ("raise", "Add your raise", &["funding_ask", "incorporation_country"]),
    ("funds", "Add your use of funds", &["use_of_funds"]),
    ("team", "Add your team", &["team_background"]),
];

/// Below this share of its points, an area of the Angel Score is worth working on.
const WEAK_PERCENT: i32 = 60;

/// Kevin reads a new deck in a minute or two; after this it didn't work.
const READING_MINUTES: i64 = 10;

fn choose(f: Facts) -> NextStep {
    let mut status = Vec::new();
    if f.founder {
        match f.deck {
            Deck::None => {}
            Deck::Reading => status.push(Status { text: "Reading deck".into(), ok: false }),
            Deck::Unread => status.push(Status { text: "Deck not read".into(), ok: false }),
            Deck::Read => status.push(Status { text: "Deck read".into(), ok: true }),
        }
        let total = SECTIONS.len();
        let all = f.pitch_done == total;
        let text = if all { "Pitch data complete".into() } else { format!("Pitch data {} of {total}", f.pitch_done) };
        status.push(Status { text, ok: all });
    }
    let step = |kind, title: String, detail: Option<&str>, action| NextStep { kind, title, detail: detail.map(Into::into), action, status };
    let to = |to, value: Option<String>, label| Some(Action { to, value, label });
    let other = if f.founder { "investor" } else { "founder" };

    if let Some((id, name)) = f.request {
        let name = name.unwrap_or_else(|| if f.founder { "An investor" } else { "A founder" }.into());
        return step("reply", format!("{name} wants to connect with you"), Some("Reply within 48 hours to keep momentum."), to("match", Some(id.to_string()), "Review"));
    }
    if f.founder {
        match f.deck {
            Deck::None => return step("deck", "Upload your pitch deck".into(), None, to("profile", None, "Upload deck")),
            Deck::Reading => return step("deck", "Kevin is reading your deck".into(), Some("This takes a minute or two."), None),
            Deck::Unread => return step("deck", "Kevin couldn't read your deck".into(), Some("Upload it again as a PDF."), to("profile", None, "Upload deck")),
            Deck::Read => {}
        }
    }
    if let Some(p) = f.missing.first() {
        return step(p.kind, p.title.into(), p.detail, to("edit", Some(p.key.into()), "Add it"));
    }
    if let Some(name) = f.met {
        return step("outcome", format!("How did it go with {name}?"), Some("Kevin uses it to pick better matches."), to("kevin", Some(format!("My intro with {name}: ")), "Tell Kevin"));
    }
    if let Some((id, name, criteria)) = f.pick {
        let title = if f.founder { format!("Ask for an intro to {name}") } else { format!("Meet {name}") };
        return step("intro", title, criteria.as_deref(), to("match", Some(id.to_string()), "See match"));
    }
    if let Some((area, points, of)) = f.weak {
        let (key, title) = match area {
            "Team" => ("team", "Strengthen your team section"),
            "Traction" => ("traction", "Strengthen your traction section"),
            "Product" => ("problem", "Strengthen your problem & solution"),
            _ => ("market", "Strengthen your market & model"),
        };
        return step("score", title.into(), Some(&format!("{area} is the lowest part of your Angel Score: {points} of {of}.")), to("edit", Some(key.into()), "Improve it"));
    }
    if f.waiting > 0 {
        let s = if f.waiting == 1 { "" } else { "s" };
        return step("waiting", format!("Waiting to hear from {} {other}{s}", f.waiting), Some("Kevin tells you as soon as they answer."), None);
    }
    let action = if f.has_matches { to("matches", None, "See your matches") } else { None };
    step("done", "You're all set".into(), Some("Kevin looks for new matches every week."), action)
}

fn filled(v: Option<&Value>) -> bool {
    v.and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
}

fn section_done(pitch: Option<&Value>, key: &str, fields: &[&str]) -> bool {
    let Some(p) = pitch else { return false };
    if key == "team" {
        let named = p["team_members"].as_array().is_some_and(|m| m.iter().any(|m| filled(m.get("name"))));
        if !named {
            return false;
        }
    }
    fields.iter().all(|f| filled(p.get(*f)))
}

fn internal(e: impl std::fmt::Display) -> (StatusCode, String) {
    tracing::error!("next step: {e}");
    (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string())
}

async fn get_next_step(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Option<NextStep>>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    let founder = match user.role.as_str() {
        "STARTUP" => true,
        "INVESTOR" => false,
        _ => return Ok(Json(None)),
    };
    let (requests, deals, picks, met) = tokio::join!(
        kevin_matches::received_intros(&state, user.id),
        kevin_matches::deals(&state, user.id),
        kevin_matches::fetch_kevin_matches_for_user(&state, user.id, None),
        super::kevin_feedback::intro_to_ask_about(&state, user.id),
    );
    let (deals, picks) = (deals?, picks?);
    let request = requests?
        .into_iter()
        .find(|r| r.intro_accepted_at.is_none() && r.intro_passed_at.is_none())
        .map(|r| (r.id, r.company_name.or(r.firm_name).filter(|n| !n.trim().is_empty())));
    let recent = chrono::Utc::now() - chrono::Duration::days(30);
    let mut facts = Facts {
        founder,
        request,
        deck: Deck::None,
        missing: Vec::new(),
        pitch_done: 0,
        met,
        pick: best_pick(&state, &picks).await?,
        weak: None,
        waiting: deals.iter().filter(|d| d.direction == "sent" && d.status == "requested" && d.requested_at > recent).count(),
        has_matches: !picks.is_empty(),
    };
    let gaps = crate::match_criteria::gaps(&state, user.id, &user.role).await.map_err(internal)?;
    facts.missing.extend(gaps.into_iter().map(|g| gap_part(founder, g)));
    if founder {
        founder_facts(&state, user.id, user.is_basic || user.is_pro, &mut facts).await?;
    } else {
        facts.missing.extend(investor_missing(&state, user.id).await?);
    }
    Ok(Json(Some(choose(facts))))
}

async fn founder_facts(state: &AppState, id: Uuid, paid: bool, f: &mut Facts) -> Result<(), (StatusCode, String)> {
    // Has a deck, has text from this deck, uploaded a moment ago, has the
    // details an intro request needs.
    let profile: Option<(bool, bool, bool, bool)> = sqlx::query_as(
        "SELECT NULLIF(TRIM(pitch_deck_url), '') IS NOT NULL, \
                NULLIF(TRIM(deck_text), '') IS NOT NULL AND deck_read_at IS NOT NULL AND deck_read_at >= COALESCE(deck_uploaded_at, deck_read_at), \
                COALESCE(deck_uploaded_at > now() - make_interval(mins => $2), FALSE), \
                NULLIF(TRIM(company_name), '') IS NOT NULL AND NULLIF(TRIM(one_liner), '') IS NOT NULL \
                    AND NULLIF(TRIM(stage), '') IS NOT NULL AND NULLIF(TRIM(sector), '') IS NOT NULL \
           FROM profiles WHERE user_id = $1",
    )
    .bind(id)
    .bind(READING_MINUTES as i32)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?;
    let (has_deck, read, new, details) = profile.unwrap_or_default();
    f.deck = match (has_deck, read, new) {
        (false, ..) => Deck::None,
        (_, true, _) => Deck::Read,
        (_, _, true) => Deck::Reading,
        _ => Deck::Unread,
    };
    if !details {
        f.missing.push(Part { kind: "profile", key: "company", title: "Finish your company details", detail: None });
    }
    let pitch: Option<Value> = sqlx::query_scalar("SELECT to_jsonb(p) FROM pitches p WHERE created_by = $1 ORDER BY created_at DESC LIMIT 1")
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(internal)?;
    for (key, title, fields) in SECTIONS {
        if section_done(pitch.as_ref(), key, fields) {
            f.pitch_done += 1;
        } else {
            f.missing.push(Part { kind: "pitch", key, title, detail: None });
        }
    }
    // The breakdown is part of Basic and Pro.
    if paid {
        f.weak = super::angel_score::rating_of(&state.db, id)
            .await
            .map_err(internal)?
            .and_then(|r| r.weakest())
            .filter(|(_, points, of)| points * 100 < of * WEAK_PERCENT);
    }
    Ok(())
}

async fn investor_missing(state: &AppState, id: Uuid) -> Result<Vec<Part>, (StatusCode, String)> {
    let p: Option<Value> = sqlx::query_scalar("SELECT to_jsonb(p) FROM investor_profiles p WHERE user_id = $1")
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(internal)?;
    let p = p.unwrap_or_default();
    let list = |k: &str| p[k].as_array().is_some_and(|a| !a.is_empty());
    let mut out = Vec::new();
    if !filled(p.get("investment_thesis")) && !filled(p.get("bio")) {
        out.push(Part { kind: "profile", key: "thesis", title: "Add your investment thesis", detail: None });
    }
    if !list("stages") || !list("sectors") {
        out.push(Part { kind: "profile", key: "focus", title: "Choose your stages and sectors", detail: None });
    }
    if p["ticket_size_min"].is_null() && p["ticket_size_max"].is_null() {
        out.push(Part { kind: "profile", key: "focus", title: "Add your cheque size", detail: None });
    }
    Ok(out)
}

/// The best match they can still ask to meet. Leaves out weak ones, and
/// people Kevin isn't writing to at the moment.
async fn best_pick(state: &AppState, picks: &[kevin_matches::KevinMatch]) -> Result<Option<(Uuid, String, Option<String>)>, (StatusCode, String)> {
    let open = picks.iter().filter(|p| p.intro_requested_at.is_none() && p.score >= OUTSIDE_STARTUP_MIN_FIT);
    for p in open.take(10) {
        let named = |n: &Option<String>| n.clone().filter(|n| !n.trim().is_empty());
        let Some(name) = named(&p.firm_name).or_else(|| named(&p.company_name)) else { continue };
        if p.matched_user_id.is_none() {
            let email: Option<String> = sqlx::query_scalar(
                "SELECT c.email FROM kevin_matches km JOIN connector_network_contacts c ON c.id = km.contact_id WHERE km.id = $1 AND c.email IS NOT NULL",
            )
            .bind(p.id)
            .fetch_optional(&state.db)
            .await
            .map_err(internal)?;
            let Some(email) = email else { continue };
            if super::outside_email::resting(&state.db, &email).await.map_err(internal)?.is_some() {
                continue;
            }
        }
        return Ok(Some((p.id, name, p.criteria.as_ref().map(|c| c.text.clone()))));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn founder() -> Facts {
        Facts { founder: true, request: None, deck: Deck::Read, missing: vec![], pitch_done: 7, met: None, pick: None, weak: None, waiting: 0, has_matches: false }
    }
    fn part() -> Part {
        Part { kind: "pitch", key: "traction", title: "Add your traction", detail: None }
    }

    /// Each step wins over all the ones after it.
    #[test]
    fn founder_order() {
        let id = Uuid::nil();
        let mut f = Facts {
            request: Some((id, None)), deck: Deck::None, missing: vec![part()], pitch_done: 6, met: Some("Acme".into()),
            pick: Some((id, "Beta".into(), Some("You meet 3 of their 4 criteria".into()))), weak: Some(("Traction", 9, 18)), waiting: 2, has_matches: true, ..founder()
        };
        let clone = |f: &Facts| Facts {
            founder: f.founder, request: f.request.clone(), deck: f.deck, missing: f.missing.iter().map(|_| part()).collect(), pitch_done: f.pitch_done,
            met: f.met.clone(), pick: f.pick.clone(), weak: f.weak, waiting: f.waiting, has_matches: f.has_matches,
        };
        assert_eq!(choose(clone(&f)).title, "An investor wants to connect with you");
        f.request = None;
        assert_eq!(choose(clone(&f)).title, "Upload your pitch deck");
        f.deck = Deck::Reading;
        assert_eq!(choose(clone(&f)).action, None);
        f.deck = Deck::Unread;
        assert_eq!(choose(clone(&f)).title, "Kevin couldn't read your deck");
        f.deck = Deck::Read;
        assert_eq!(choose(clone(&f)).title, "Add your traction");
        f.missing.clear();
        assert_eq!(choose(clone(&f)).title, "How did it go with Acme?");
        f.met = None;
        assert_eq!(choose(clone(&f)).title, "Ask for an intro to Beta");
        f.pick = None;
        assert_eq!(choose(clone(&f)).detail.as_deref(), Some("Traction is the lowest part of your Angel Score: 9 of 18."));
        f.weak = None;
        assert_eq!(choose(clone(&f)).title, "Waiting to hear from 2 investors");
        f.waiting = 0;
        assert_eq!(choose(f).action.map(|a| a.to), Some("matches"));
    }

    #[test]
    fn status_says_what_is_done() {
        let texts = |f| choose(f).status.into_iter().map(|s| (s.text, s.ok)).collect::<Vec<_>>();
        assert_eq!(texts(founder()), [("Deck read".to_string(), true), ("Pitch data complete".to_string(), true)]);
        assert_eq!(texts(Facts { deck: Deck::Unread, pitch_done: 6, ..founder() }), [("Deck not read".to_string(), false), ("Pitch data 6 of 7".to_string(), false)]);
        assert!(texts(Facts { founder: false, ..founder() }).is_empty());
    }

    #[test]
    fn investor_words() {
        let f = Facts { founder: false, deck: Deck::None, waiting: 1, ..founder() };
        assert_eq!(choose(f).title, "Waiting to hear from 1 founder");
        let f = Facts { founder: false, deck: Deck::None, pick: Some((Uuid::nil(), "Beta".into(), None)), ..founder() };
        assert_eq!(choose(f).title, "Meet Beta");
    }

    #[test]
    fn sections() {
        let p = serde_json::json!({"problem": "x", "solution": " ", "team_members": [{"name": ""}], "traction": "y"});
        assert!(!section_done(Some(&p), "problem", &["problem", "solution"]));
        assert!(!section_done(Some(&p), "team", &[]));
        assert!(section_done(Some(&p), "traction", &["traction"]));
        assert!(!section_done(None, "traction", &["traction"]));
    }
}
