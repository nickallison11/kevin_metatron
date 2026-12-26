//! Kevin's emails to people outside metatron (2026-12-22, rule 2026-12-26).
//!
//! A request goes out within minutes, unless Kevin wrote to that person in
//! the last 7 days: then it waits, and everyone who asked meanwhile goes into
//! one email. After three emails in a row without an answer Kevin leaves them
//! alone for 90 days. The recipient answers each request separately, or stops
//! all of it with one link or by replying "stop". Members always hear
//! straight away. The dates are worked out in SQL (migration 0149).

use std::sync::Arc;

use axum::http::StatusCode;
use uuid::Uuid;

use super::{kevin_matches::intro_test_email, reach_out};
use crate::{email, state::AppState};

/// The most people in one email; the rest go in the next one.
const MAX_PER_EMAIL: i64 = 10;

/// Puts a requested intro in the next email to them.
pub async fn queue<'e>(db: impl sqlx::PgExecutor<'e>, match_id: Uuid, contact_id: Uuid, email: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO outside_queue (match_id, contact_id, email) VALUES ($1, $2, LOWER(TRIM($3)))
         ON CONFLICT (match_id) DO UPDATE SET contact_id = EXCLUDED.contact_id, email = EXCLUDED.email, created_at = NOW(), tried_at = NULL
          WHERE outside_queue.sent_at IS NULL",
    )
    .bind(match_id)
    .bind(contact_id)
    .bind(email)
    .execute(db)
    .await
    .map(|_| ())
}

/// "Monday 28 December" when a request to them has to wait; None when it goes
/// out within minutes.
pub async fn held_until(db: &sqlx::PgPool, address: &str) -> Option<String> {
    sqlx::query_scalar::<_, Option<chrono::DateTime<chrono::Utc>>>("SELECT NULLIF(outside_send_at($1), now())")
        .bind(address)
        .fetch_one(db)
        .await
        .map_err(|e| tracing::error!("outside email: {e}"))
        .ok()
        .flatten()
        .map(day)
}

pub fn day(at: chrono::DateTime<chrono::Utc>) -> String {
    at.format("%A %-d %B").to_string()
}

/// Until when Kevin leaves this address alone, if it does.
async fn paused_until(db: &sqlx::PgPool, address: &str) -> Result<Option<String>, sqlx::Error> {
    let until: Option<chrono::DateTime<chrono::Utc>> = sqlx::query_scalar("SELECT outside_paused_until($1)").bind(address).fetch_one(db).await?;
    Ok(until.map(day))
}

/// Why nobody can be introduced to this address right now, if so.
pub async fn resting(db: &sqlx::PgPool, address: &str) -> Result<Option<String>, sqlx::Error> {
    Ok(paused_until(db, address).await?.map(|d| format!("They haven't answered my last three emails, so I'm not writing to them again before {d}.")))
}

/// The same, as the error for a refused intro request.
pub async fn not_resting(db: &sqlx::PgPool, address: &str) -> Result<(), (StatusCode, String)> {
    match resting(db, address).await {
        Ok(None) => Ok(()),
        Ok(Some(why)) => Err((StatusCode::CONFLICT, why)),
        Err(e) => {
            tracing::error!("outside email: {e}");
            Err((StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong. Try again in a moment.".into()))
        }
    }
}

/// They answered, so earlier emails no longer count as ignored.
pub async fn answered(db: &sqlx::PgPool, address: &str) {
    if let Err(e) = sqlx::query("UPDATE outside_emails SET answered_at = NOW() WHERE address_hash = outside_hash($1) AND answered_at IS NULL")
        .bind(address)
        .execute(db)
        .await
    {
        tracing::error!("outside email: {e}");
    }
}

pub fn start_task(state: Arc<AppState>) {
    let every = std::env::var("OUTSIDE_EMAIL_CHECK_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(300);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(every)).await;
            if let Err(e) = run(&state).await {
                tracing::error!("outside email: {e}");
            }
        }
    });
}

/// Sends what may go out now, and hands back what can't.
async fn run(state: &Arc<AppState>) -> Result<(), sqlx::Error> {
    let due: Vec<String> = sqlx::query_scalar(
        r#"SELECT DISTINCT q.email FROM outside_queue q
             JOIN kevin_matches km ON km.id = q.match_id
             JOIN users u ON u.id = km.for_user_id AND NOT COALESCE(u.is_suspended, false)
            WHERE q.sent_at IS NULL
              AND (q.tried_at IS NULL OR q.tried_at < NOW() - INTERVAL '1 hour')
              AND km.intro_requested_at IS NOT NULL AND km.intro_accepted_at IS NULL AND km.intro_passed_at IS NULL
              AND (outside_send_at(q.email) <= now() OR outside_paused_until(q.email) IS NOT NULL)"#,
    )
    .fetch_all(&state.db)
    .await?;
    for address in due {
        if super::unsubscribe::is_suppressed(&state.db, &address).await {
            super::unsubscribe::opt_out(&state.db, &address).await?;
            continue;
        }
        if resting(&state.db, &address).await?.is_some() {
            hand_back(state, &address, true).await?;
            continue;
        }
        match crate::email_check::check_address(state, &address).await {
            Some("ok") => send(state, &address).await?,
            Some(_) => hand_back(state, &address, false).await?,
            None => continue,
        }
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Entry {
    match_id: Uuid,
    contact_id: Uuid,
    user_id: Uuid,
    role: String,
    own_contact: bool,
    message: Option<String>,
    share_deck: bool,
}

async fn send(state: &Arc<AppState>, address: &str) -> Result<(), sqlx::Error> {
    // Marked as sent first: a crash half way loses one email rather than
    // sending it twice.
    let mut tx = state.db.begin().await?;
    let ids: Vec<Uuid> = sqlx::query_scalar(
        r#"UPDATE outside_queue SET sent_at = NOW() WHERE sent_at IS NULL AND match_id IN (
               SELECT q.match_id FROM outside_queue q
                 JOIN kevin_matches km ON km.id = q.match_id
                 JOIN users u ON u.id = km.for_user_id AND NOT COALESCE(u.is_suspended, false)
                WHERE q.email = $1 AND q.sent_at IS NULL
                  AND km.intro_requested_at IS NOT NULL AND km.intro_accepted_at IS NULL AND km.intro_passed_at IS NULL
                ORDER BY q.created_at LIMIT $2)
           RETURNING match_id"#,
    )
    .bind(address)
    .bind(MAX_PER_EMAIL)
    .fetch_all(&mut *tx)
    .await?;
    if ids.is_empty() {
        return Ok(());
    }
    let log: Uuid = sqlx::query_scalar("INSERT INTO outside_emails (address_hash) VALUES (outside_hash($1)) RETURNING id")
        .bind(address)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    if compose_and_send(state, address, &ids).await {
        tracing::info!("outside email: {} intro(s) in one email", ids.len());
    } else {
        tracing::warn!("outside email: not sent, trying again in an hour");
        let mut tx = state.db.begin().await?;
        sqlx::query("UPDATE outside_queue SET sent_at = NULL, tried_at = NOW() WHERE match_id = ANY($1)").bind(&ids).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM outside_emails WHERE id = $1").bind(log).execute(&mut *tx).await?;
        tx.commit().await?;
    }
    Ok(())
}

async fn compose_and_send(state: &Arc<AppState>, address: &str, ids: &[Uuid]) -> bool {
    let entries: Vec<Entry> = match sqlx::query_as(
        r#"SELECT q.match_id, q.contact_id, km.for_user_id AS user_id, u.role::text AS role, km.match_type = 'own_contact' AS own_contact,
                  COALESCE(NULLIF(TRIM(km.intro_reasoning), ''), km.reasoning) AS message,
                  COALESCE((SELECT r.share_deck FROM contact_reach_outs r WHERE r.match_id = km.id LIMIT 1), true) AS share_deck
             FROM outside_queue q JOIN kevin_matches km ON km.id = q.match_id JOIN users u ON u.id = km.for_user_id
            WHERE q.match_id = ANY($1) ORDER BY q.created_at"#,
    )
    .bind(ids)
    .fetch_all(&state.db)
    .await
    {
        Ok(e) => e,
        Err(e) => {
            tracing::error!("outside email: {e}");
            return false;
        }
    };
    let Some(block_url) = super::unsubscribe::contact_block_url(state, address).await else { return false };
    let mut people = Vec::new();
    for e in &entries {
        let Some(sender) = reach_out::sender_for_email(state, e.user_id, &e.role).await else { return false };
        let Some(intro_url) = super::outside_intro::create_link(state, e.match_id, e.contact_id).await else { return false };
        let deck = sender
            .deck_url
            .as_deref()
            .filter(|_| e.share_deck)
            .map(|u| crate::deck_store::signed_url(state, u, chrono::Duration::days(30)));
        people.push((e, sender, intro_url, deck));
    }
    if people.is_empty() {
        return false;
    }
    let cards: Vec<email::ReachOut> = people
        .iter()
        .map(|(e, s, intro_url, deck)| email::ReachOut {
            from_name: &s.name,
            from_person: s.person.as_deref(),
            message: e.message.as_deref().unwrap_or_default(),
            by_kevin: !e.own_contact,
            about: s.about.as_deref(),
            facts: &s.facts,
            website: s.website.as_deref(),
            deck_url: deck.as_deref(),
            answer: email::Answer::Outside(intro_url),
        })
        .collect();
    let who = if entries.iter().all(|e| e.role == "STARTUP") {
        "founders"
    } else if entries.iter().all(|e| e.role == "INVESTOR") {
        "investors"
    } else {
        "people"
    };
    let title = match cards.as_slice() {
        [one] => format!("{} would like to meet you", one.from_name),
        many => format!("{} {who} would like to meet you", many.len()),
    };
    let html = email::outside_email_html(&title, &cards, &format!("{}/privacy", state.frontend_url), &block_url);
    // With the test inbox set, nothing reaches the real person.
    let to = intro_test_email().unwrap_or_else(|| address.to_string());
    // Replies come to Kevin, not to one of the senders: `answer_reply`.
    email::send_on_behalf(&state.http_client, state.resend_api_key.as_deref(), &state.email_from, &to, &title, &html, None).await
}

/// The address stopped working, or its owner is being left alone: the
/// messages go back to the people who wrote them, along with the week's
/// allowance.
async fn hand_back(state: &Arc<AppState>, address: &str, resting: bool) -> Result<(), sqlx::Error> {
    let rows: Vec<(Uuid, bool, String, String)> = sqlx::query_as(
        r#"SELECT km.id, km.match_type = 'own_contact', u.email, contact_label(c.firm_or_company, c.name)
             FROM outside_queue q JOIN kevin_matches km ON km.id = q.match_id JOIN users u ON u.id = km.for_user_id
             JOIN connector_network_contacts c ON c.id = q.contact_id
            WHERE q.email = $1 AND q.sent_at IS NULL"#,
    )
    .bind(address)
    .fetch_all(&state.db)
    .await?;
    for (match_id, own, owner, name) in rows {
        let mut tx = state.db.begin().await?;
        sqlx::query("UPDATE contact_reach_outs SET sent_at = NULL, confirmed_at = NULL, match_id = NULL WHERE match_id = $1").bind(match_id).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM outside_queue WHERE match_id = $1").bind(match_id).execute(&mut *tx).await?;
        let undo = if own { "DELETE FROM kevin_matches WHERE id = $1" } else { "UPDATE kevin_matches SET intro_requested_at = NULL WHERE id = $1" };
        sqlx::query(undo).bind(match_id).execute(&mut *tx).await?;
        tx.commit().await?;
        let html = email::not_delivered_html(&name, resting);
        email::send_email(&state.http_client, state.resend_api_key.as_deref(), &state.email_from, &owner, &format!("Your message to {name} wasn't sent"), &html).await;
    }
    Ok(())
}

/// Someone answered one of these emails by replying. Returns Kevin's answer, or
/// None when this address never got one.
pub async fn answer_reply(state: &AppState, from: &str, text: &str) -> Option<&'static str> {
    let known: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM outside_queue WHERE email = LOWER(TRIM($1)) AND sent_at IS NOT NULL)")
        .bind(from)
        .fetch_one(&state.db)
        .await
        .unwrap_or(false);
    if !known {
        return None;
    }
    if !wants_to_stop(text) {
        answered(&state.db, from).await;
        return Some("Hi, I can't pass on email replies. To answer someone, use \"I'd like to meet\" or \"Not for us\" under their message in my email.\n\nTo stop these emails, reply STOP.");
    }
    match super::unsubscribe::opt_out(&state.db, from).await {
        Ok(()) => {
            tracing::info!("outside email: opted out by reply");
            Some("Done. I won't email you again, for anyone.")
        }
        Err(e) => {
            tracing::error!("outside email: opt-out by reply failed: {e}");
            Some("Sorry, that didn't work. Please use the \"Don't contact me again\" link in my email.")
        }
    }
}

/// Whether a reply asks us to stop. Looks at what they wrote, not at the
/// quoted email under it, which has "Don't contact me again" in it.
fn wants_to_stop(text: &str) -> bool {
    let text = text.replace('\u{2019}', "'").to_lowercase();
    let own: Vec<&str> = text
        .lines()
        .map(str::trim)
        .take_while(|l| {
            !(l.starts_with('>') || l.ends_with("wrote:") || l.ends_with("schrieb:") || l.starts_with("from:") || l.starts_with("von:")
                || l.starts_with("-----") || l.starts_with("_____") || l.contains("would like to meet you"))
        })
        .collect();
    let own = own.join(" ");
    let bare = own.trim().trim_matches(|c: char| !c.is_alphanumeric());
    if bare == "stop" || bare.starts_with("stop ") && bare.split_whitespace().count() <= 3 && !bare.starts_with("stop by") {
        return true;
    }
    [
        "unsubscribe", "opt out", "opt-out", "remove me", "remove my", "take me off", "delete my", "stop emailing", "stop contacting", "stop sending",
        "stop writing", "stop these", "stop mailing", "please stop", "don't contact", "do not contact", "don't email", "do not email", "don't write",
        "do not write", "no more emails", "not contact me", "not email me", "leave me alone", "is spam", "abmelden", "nicht mehr kontaktieren",
        "keine weiteren", "keine e-mails", "keine mails",
    ]
    .iter()
    .any(|p| own.contains(p))
}

#[cfg(test)]
mod tests {
    use super::wants_to_stop;

    #[test]
    fn stop_replies() {
        for yes in ["STOP", "Stop.", "please stop emailing me", "Don\u{2019}t contact me again", "Unsubscribe\n\n> hi", "Bitte abmelden", "Remove me from this list", "stop please"] {
            assert!(wants_to_stop(yes), "{yes}");
        }
        for no in [
            "Sounds good, happy to talk",
            "Not for us, thanks",
            "Stop by our office on Thursday",
            "Yes please\n\nOn Mon, Kevin wrote:\n> Don't contact me again",
            "Happy to meet\n> unsubscribe",
            "",
        ] {
            assert!(!wants_to_stop(no), "{no}");
        }
    }
}
