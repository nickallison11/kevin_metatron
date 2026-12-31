//! Feedback Kevin picks up in conversation: how an intro went, why a match
//! is or isn't right, and what the user does or doesn't want. Kevin saves it
//! with the record_feedback tool, sees what's already saved in his context,
//! and gets a short list of intros to ask about.

use serde_json::{json, Value};
use uuid::Uuid;

use crate::state::AppState;

const OUTCOMES: &[&str] = &[
    "met", "not_met_yet", "no_meeting", "good_match", "poor_match",
    "follow_up", "investing", "passed", "declined",
];
const REASONS: &[&str] = &[
    "too_early", "too_late", "sector", "ticket_size", "traction",
    "team", "geography", "not_now", "other",
];
/// Outcomes that close an intro: Kevin stops asking about it.
const FINAL_OUTCOMES: &[&str] = &["no_meeting", "poor_match", "investing", "passed", "declined"];
/// Marks the follow-ups section in the system prompt (see run_kevin_with_tools).
pub(crate) const FOLLOW_UP_HEADING: &str = "## Intro follow-ups";

const DESCRIPTION: &str = "Save what the user tells you about how an intro or meeting went, why a match is or isn't right for them, or what they do or don't want (sectors, stages, ticket size, geography, kind of investor or startup). Call it as soon as they say it, without asking permission. If they'd rather not say how an intro went, save that too, with no outcome (detail: \"Didn't want to say\").";

fn properties() -> Value {
    json!({
        "kind": {
            "type": "string",
            "enum": ["intro_outcome", "preference", "not_feedback"],
            "description": "intro_outcome: about a specific match or intro. preference: what the user wants in general. not_feedback: their message doesn't say how an intro went or what they want (they asked for something else, or changed the subject); nothing is saved."
        },
        "about_user_id": {
            "type": "string",
            "description": "UUID of the match or intro it's about (from lookup_match or the intro follow-ups list). Required for intro_outcome."
        },
        "outcome": {
            "type": "string",
            "enum": OUTCOMES,
            "description": "For intro_outcome: what happened."
        },
        "reason": {
            "type": "string",
            "enum": REASONS,
            "description": "Why it wasn't a fit, if they said."
        },
        "detail": {
            "type": "string",
            "description": "One sentence with the user's point, in their words where possible."
        }
    })
}

pub(crate) fn tool_for_anthropic() -> Value {
    json!({
        "name": "record_feedback",
        "description": DESCRIPTION,
        "input_schema": {
            "type": "object",
            "properties": properties(),
            "required": ["kind", "detail"]
        }
    })
}

pub(crate) fn tool_for_gemini() -> Value {
    json!({
        "name": "record_feedback",
        "description": DESCRIPTION,
        "parameters": {
            "type": "object",
            "properties": properties(),
            "required": ["kind", "detail"]
        }
    })
}

fn optional_enum(input: &Value, field: &str, allowed: &[&str]) -> Result<Option<String>, String> {
    match input[field].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(v) if allowed.contains(&v) => Ok(Some(v.to_string())),
        Some(v) => Err(format!("Not saved: '{v}' isn't a valid {field}. Use one of: {}.", allowed.join(", "))),
    }
}

/// The detail, starting with who it's about unless it already names them.
fn with_name(name: &str, detail: &str) -> String {
    let name = name.trim();
    if name.is_empty() || detail.to_lowercase().contains(&name.to_lowercase()) {
        detail.to_string()
    } else {
        format!("About {name}: {detail}")
    }
}

pub(crate) async fn record(state: &AppState, user_id: Uuid, input: &Value) -> String {
    let kind = input["kind"].as_str().unwrap_or("");
    // The reply to "How did it go with X?" always goes through this tool, also
    // when the user wrote about something else (saved as an outcome until 2026-12-31).
    if kind == "not_feedback" {
        return "Nothing saved, and don't say anything was. Now do what the user's message asks, with your other tools where needed.".to_string();
    }
    if kind != "intro_outcome" && kind != "preference" {
        return "Not saved: kind must be intro_outcome or preference.".to_string();
    }
    let detail = input["detail"].as_str().unwrap_or("").trim();
    if detail.is_empty() {
        return "Not saved: detail is empty.".to_string();
    }
    let outcome = match optional_enum(input, "outcome", OUTCOMES) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let reason = match optional_enum(input, "reason", REASONS) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let about = match input["about_user_id"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(s) => match s.parse::<Uuid>() {
            Ok(id) => Some(id),
            Err(_) => return "Not saved: about_user_id isn't a valid ID.".to_string(),
        },
    };
    // Kevin often has only the Match ID (that's what the intro and match
    // lists show): take it and use the other side of that match
    // (2026-12-17: a founder's reason for passing on an intro was lost).
    // A match who isn't a metatron member has no account to point at: it's
    // saved without one, with their name in the detail.
    let mut outside = None;
    let about = match about {
        Some(id) => {
            let found = sqlx::query_as::<_, (Option<Uuid>, Option<String>)>(
                "SELECT CASE WHEN for_user_id = $2 THEN matched_user_id ELSE for_user_id END, display_name
                   FROM kevin_matches
                  WHERE id = $1 AND (for_user_id = $2 OR matched_user_id = $2)",
            )
            .bind(id)
            .bind(user_id)
            .fetch_optional(&state.db)
            .await;
            match found {
                Ok(Some((Some(other), _))) => Some(other),
                Ok(Some((None, name))) => {
                    outside = Some(name.unwrap_or_default());
                    None
                }
                Ok(None) => Some(id),
                Err(e) => {
                    tracing::error!("record_feedback match lookup failed: {e}");
                    return "Not saved: database error.".to_string();
                }
            }
        }
        None => None,
    };
    let named = outside.as_deref().map(|name| with_name(name, detail));
    let detail = named.as_deref().unwrap_or(detail);
    if kind == "intro_outcome" && about.is_none() && outside.is_none() {
        return "Not saved: intro_outcome needs about_user_id. Call lookup_match to find it.".to_string();
    }
    if let Some(other) = about {
        let related: bool = sqlx::query_scalar(
            r#"SELECT EXISTS(SELECT 1 FROM kevin_matches
                             WHERE (for_user_id = $1 AND matched_user_id = $2)
                                OR (for_user_id = $2 AND matched_user_id = $1))
                   OR EXISTS(SELECT 1 FROM introductions
                             WHERE (investor_user_id = $1 AND startup_user_id = $2)
                                OR (investor_user_id = $2 AND startup_user_id = $1))"#,
        )
        .bind(user_id)
        .bind(other)
        .fetch_one(&state.db)
        .await
        .unwrap_or(false);
        if !related {
            return "Not saved: that person isn't one of this user's matches or intros.".to_string();
        }
    }

    let duplicate: bool = sqlx::query_scalar(
        r#"SELECT EXISTS(SELECT 1 FROM kevin_feedback
                          WHERE user_id = $1 AND kind = $2 AND about_user_id IS NOT DISTINCT FROM $3
                            AND LOWER(TRIM(detail)) = LOWER($4))"#,
    )
    .bind(user_id)
    .bind(kind)
    .bind(about)
    .bind(detail)
    .fetch_one(&state.db)
    .await
    .unwrap_or(false);
    if duplicate {
        return "Saved.".to_string();
    }

    let saved = sqlx::query(
        r#"INSERT INTO kevin_feedback (user_id, about_user_id, kind, outcome, reason, detail, source)
           VALUES ($1, $2, $3, $4, $5, $6, $7)"#,
    )
    .bind(user_id)
    .bind(about)
    .bind(kind)
    .bind(&outcome)
    .bind(&reason)
    .bind(detail)
    .bind("chat")
    .execute(&state.db)
    .await;

    match saved {
        Ok(_) => "Saved.".to_string(),
        Err(e) => {
            tracing::error!("record_feedback insert failed: {e}");
            "Not saved: database error.".to_string()
        }
    }
}

const NAME_SQL: &str = "COALESCE(NULLIF(TRIM(p.company_name), ''), NULLIF(TRIM(ip.firm_name), ''), 'a contact')";

/// The user's saved feedback, newest first, for every channel's context.
pub(crate) async fn saved_section(state: &AppState, user_id: Uuid) -> String {
    let rows: Vec<(String, Option<String>, String, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(&format!(
        r#"SELECT f.kind,
                  CASE WHEN f.about_user_id IS NULL THEN NULL ELSE {NAME_SQL} END,
                  f.detail, f.created_at
           FROM kevin_feedback f
           LEFT JOIN profiles p ON p.user_id = f.about_user_id
           LEFT JOIN investor_profiles ip ON ip.user_id = f.about_user_id
           WHERE f.user_id = $1
           ORDER BY f.created_at DESC
           LIMIT 15"#
    ))
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    if rows.is_empty() {
        return String::new();
    }
    let lines: Vec<String> = rows
        .into_iter()
        .map(|(kind, about, detail, at)| {
            let date = at.format("%Y-%m-%d");
            match (kind.as_str(), about) {
                ("intro_outcome", Some(name)) => format!("- {date}, about {name}: {detail}"),
                _ => format!("- {date}: {detail}"),
            }
        })
        .collect();
    format!(
        "\nWhat this user has told you (saved feedback, newest first; don't ask for it again):\n{}",
        lines.join("\n")
    )
}

/// Intros worth asking about: accepted a week or more ago, or passed on by
/// this user recently, with no answer saved yet. Also returns a one-line
/// instruction for the opening "Hi" of a conversation (the models follow it
/// far more reliably than the general rule in the section) and the question
/// it asks, so the reply to that question can be made to call record_feedback.
///
/// `may_ask`: whether Kevin may bring the question up himself (the user's own
/// AI over MCP). In his own channels only the opening instruction makes him
/// ask, on a greeting: left to judge "small talk", he answered "Yes" to an
/// offered intro with "How did it go with ...?" (2026-12-31).
pub(crate) async fn follow_up_section(state: &AppState, user_id: Uuid, may_ask: bool) -> (String, Option<(String, String)>) {
    let mut rows = follow_ups(state, user_id).await;
    rows.truncate(3);

    if rows.is_empty() {
        return (String::new(), None);
    }
    let (_, first_name, first_what, _) = &rows[0];
    let question = if first_what == "passed" {
        format!("You passed on {first_name}. What was missing?")
    } else {
        format!("How did it go with {first_name}?")
    };
    let opening = format!("Right now the user has just opened the chat. Reply in one short line and end with: \"{question}\"");
    let lines: Vec<String> = rows
        .into_iter()
        .map(|(id, name, what, days)| {
            if what == "passed" {
                format!("- {name} (about_user_id {id}): this user passed on the intro {days} days ago; what was missing isn't known.")
            } else {
                format!("- {name} (about_user_id {id}): intro accepted {days} days ago; whether they met and how it went isn't known.")
            }
        })
        .collect();
    let asking = if may_ask {
        "Asking: if the user's message is a greeting or small talk, or they've just got what they came for, your reply must end with this exact question about the first intro below: \"How did it go with <name>?\" Ask about only one intro per conversation, never a second one (a general question about fundraising doesn't count). Don't interrupt a task to ask. If they'd rather not say, drop it."
    } else {
        "Asking: never ask how one of these went, unless an instruction at the very end of this prompt tells you to."
    };
    let section = format!(
        "\n\n{FOLLOW_UP_HEADING}\n{asking}\n\nThese intros have no outcome saved yet:\n{}\n\nSaving: this list is the truth; anything about these in your memory notes is NOT saved. Whenever the user says how one of these went, including a short reply to your question like \"yes, it went well\", call record_feedback with its about_user_id before you reply. Only say \"Noted\" after it returns \"Saved.\".",
        lines.join("\n")
    );
    (section, Some((opening, question)))
}

/// Takes "How did it go with X?" out of a reply that wasn't meant to ask it.
/// A reply that is nothing else stays as it is.
pub(crate) fn without_follow_up(text: &str) -> String {
    const ASK: &str = "How did it go with ";
    let mut out = text.to_string();
    while let Some(at) = out.find(ASK) {
        let Some(end) = out[at..].find(['?', '\n']).filter(|e| out[at + e..].starts_with('?')) else { break };
        let before = out[..at].trim_end();
        let after = &out[at + end + 1..];
        out = if after.trim().is_empty() { before.to_string() } else { format!("{}{}", &out[..at], after.trim_start()) };
    }
    if out.trim().is_empty() { text.to_string() } else { out }
}

/// The intro the dashboard asks about: accepted one to four weeks ago. Later
/// than that only Kevin brings it up, so the card doesn't get stuck on it.
pub(crate) async fn intro_to_ask_about(state: &AppState, user_id: Uuid) -> Option<String> {
    follow_ups(state, user_id).await.into_iter().find(|(_, name, what, days)| what == "accepted" && *days <= 28 && name != "a contact").map(|r| r.1)
}

/// Who (id, name), "accepted" or "passed", and how many days ago; newest first.
async fn follow_ups(state: &AppState, user_id: Uuid) -> Vec<(Uuid, String, String, i32)> {
    sqlx::query_as(&format!(
        r#"WITH events AS (
               SELECT matched_user_id AS other_id, intro_accepted_at AS at, 'accepted' AS what
                 FROM kevin_matches
                WHERE for_user_id = $1 AND intro_accepted_at IS NOT NULL AND matched_user_id IS NOT NULL
               UNION ALL
               SELECT for_user_id, intro_accepted_at, 'accepted'
                 FROM kevin_matches
                WHERE matched_user_id = $1 AND intro_accepted_at IS NOT NULL
               UNION ALL
               SELECT for_user_id, intro_passed_at, 'passed'
                 FROM kevin_matches
                WHERE matched_user_id = $1 AND intro_passed_at IS NOT NULL
               UNION ALL
               SELECT CASE WHEN investor_user_id = $1 THEN startup_user_id ELSE investor_user_id END,
                      created_at, 'accepted'
                 FROM introductions
                WHERE LOWER(status) = 'accepted' AND (investor_user_id = $1 OR startup_user_id = $1)
               UNION ALL
               SELECT startup_user_id, created_at, 'passed'
                 FROM introductions
                WHERE LOWER(status) = 'declined' AND investor_user_id = $1
           ),
           latest AS (
               SELECT DISTINCT ON (other_id) other_id, at, what
                 FROM events
                ORDER BY other_id, at DESC
           )
           SELECT l.other_id, {NAME_SQL}, l.what,
                  EXTRACT(DAY FROM now() - l.at)::int
             FROM latest l
             LEFT JOIN profiles p ON p.user_id = l.other_id
             LEFT JOIN investor_profiles ip ON ip.user_id = l.other_id
            WHERE ((l.what = 'accepted' AND l.at BETWEEN now() - interval '120 days' AND now() - interval '7 days')
                OR (l.what = 'passed' AND l.at > now() - interval '30 days'))
              AND NOT EXISTS (
                  SELECT 1 FROM kevin_feedback f
                   WHERE f.user_id = $1 AND f.about_user_id = l.other_id
                     AND (f.outcome = ANY($2) OR f.created_at > now() - interval '14 days'
                          OR l.what = 'passed'))
            ORDER BY l.at DESC
            LIMIT 20"#
    ))
    .bind(user_id)
    .bind(FINAL_OUTCOMES.iter().map(|s| s.to_string()).collect::<Vec<String>>())
    .fetch_all(&state.db)
    .await
    .unwrap_or_else(|e| {
        tracing::warn!("kevin_feedback follow-ups query failed: {e}");
        Vec::new()
    })
}

/// What the user has told Kevin, for the match-ranking prompt: their stated
/// preferences and how past intros went. Empty when nothing is saved.
pub(crate) async fn matching_section(state: &AppState, user_id: Uuid) -> String {
    let rows: Vec<(String, Option<String>, Option<String>, Option<String>, String)> = sqlx::query_as(&format!(
        r#"SELECT f.kind,
                  CASE WHEN f.about_user_id IS NULL THEN NULL ELSE {NAME_SQL} END,
                  f.outcome, f.reason, f.detail
           FROM kevin_feedback f
           LEFT JOIN profiles p ON p.user_id = f.about_user_id
           LEFT JOIN investor_profiles ip ON ip.user_id = f.about_user_id
           WHERE f.user_id = $1
           ORDER BY f.created_at DESC
           LIMIT 20"#
    ))
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut prefs = Vec::new();
    let mut intros = Vec::new();
    for (kind, about, outcome, reason, detail) in rows {
        if kind == "preference" {
            prefs.push(format!("- {detail}"));
        } else {
            let tags: Vec<String> = [outcome, reason].into_iter().flatten().collect();
            let tags = if tags.is_empty() { String::new() } else { format!(" ({})", tags.join(", ")) };
            // No account behind it (not a member): the detail names them.
            intros.push(match about {
                Some(name) => format!("- {name}{tags}: {detail}"),
                None => format!("- {detail}{tags}"),
            });
        }
    }

    let mut out = String::new();
    if !prefs.is_empty() {
        out.push_str(&format!(
            "\n\nWhat this user has told Kevin they want (newest first; this overrides their profile). Score any candidate that clearly clashes with one of these 20 or lower:\n{}",
            prefs.join("\n")
        ));
    }
    if !intros.is_empty() {
        out.push_str(&format!(
            "\n\nHow this user's past intros went (newest first). Score candidates like the ones that went well higher, and like the ones that didn't lower:\n{}",
            intros.join("\n")
        ));
    }
    out
}

/// True when the user has saved a preference since their matches were last
/// generated, so cached matches should be regenerated with it.
pub(crate) async fn preference_since_last_matches(state: &AppState, user_id: Uuid) -> bool {
    sqlx::query_scalar(
        r#"SELECT EXISTS(
               SELECT 1 FROM kevin_feedback
                WHERE user_id = $1 AND kind = 'preference'
                  AND created_at > COALESCE(
                      (SELECT MAX(generated_at) FROM kevin_matches WHERE for_user_id = $1 AND match_type <> 'own_contact'),
                      '-infinity'::timestamptz))"#,
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await
    .unwrap_or(false)
}

/// Whether Kevin asked this follow-up question in the last 3 days, on any
/// channel; people say hi often on WhatsApp and Telegram.
pub(crate) async fn asked_recently(state: &AppState, user_id: Uuid, question: &str) -> bool {
    sqlx::query_scalar(
        r#"SELECT EXISTS(SELECT 1 FROM kevin_chat_turns
                          WHERE user_id = $1 AND role = 'assistant'
                            AND created_at > now() - interval '3 days'
                            AND strpos(content, $2) > 0)"#,
    )
    .bind(user_id)
    .bind(question)
    .fetch_one(&state.db)
    .await
    .unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::{with_name, without_follow_up};

    #[test]
    fn a_follow_up_question_is_only_asked_on_purpose() {
        for (said, sent) in [
            ("Would you like an intro to Accel? How did it go with VU Venture Partners?", "Would you like an intro to Accel?"),
            ("You can view Accel here.\n\nHow did it go with Test VC Capital II?", "You can view Accel here."),
            ("Hello. How did it go with Valor? Accel is next.", "Hello. Accel is next."),
            ("How did it go with Valor?", "How did it go with Valor?"),
            ("How did it go with Valor\nand the rest?", "How did it go with Valor\nand the rest?"),
            ("Accel meets 4 of 4 criteria.", "Accel meets 4 of 4 criteria."),
        ] {
            assert_eq!(without_follow_up(said), sent);
        }
    }

    #[test]
    fn names_who_it_is_about() {
        assert_eq!(with_name("Valor", "Too late for us"), "About Valor: Too late for us");
        assert_eq!(with_name("Valor", "Passed on valor (from the match page)."), "Passed on valor (from the match page).");
        assert_eq!(with_name(" ", "Too late for us"), "Too late for us");
    }
}
