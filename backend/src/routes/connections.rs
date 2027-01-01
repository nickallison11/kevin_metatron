use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{get, put},
    Json, Router,
};
use axum_extra::{
    headers::{authorization::Bearer, Authorization},
    TypedHeader,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::email;
use crate::identity::require_user;
use crate::routes::profile::FounderPublicDto;
use crate::state::AppState;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/following", get(list_following_founders))
        .route("/following/:user_id", axum::routing::delete(unfollow))
        .route("/:id", put(accept_connection).delete(decline_or_cancel_connection))
        .route("/", get(list_connect_handshakes).post(create_connection))
}

// --- Shared connect handshake (used by kevin_matches + deals) ----------------

pub async fn upsert_connect_request(
    pool: &PgPool,
    from_user_id: Uuid,
    to_user_id: Uuid,
) -> Result<(), sqlx::Error> {
    if from_user_id == to_user_id {
        return Ok(());
    }
    sqlx::query(
        r#"
        INSERT INTO connections (from_user_id, to_user_id, connection_type, status, requested_at)
        VALUES ($1, $2, 'connect', 'pending', NOW())
        ON CONFLICT (from_user_id, to_user_id) DO UPDATE SET
            connection_type = CASE
                WHEN connections.accepted_at IS NOT NULL THEN connections.connection_type
                ELSE 'connect'
            END,
            requested_at = CASE
                WHEN connections.accepted_at IS NOT NULL THEN connections.requested_at
                WHEN connections.declined_at IS NOT NULL OR connections.status = 'declined' THEN NOW()
                ELSE COALESCE(connections.requested_at, NOW())
            END,
            declined_at = CASE
                WHEN connections.accepted_at IS NOT NULL THEN connections.declined_at
                WHEN connections.declined_at IS NOT NULL OR connections.status = 'declined' THEN NULL
                ELSE connections.declined_at
            END,
            status = CASE
                WHEN connections.accepted_at IS NOT NULL THEN 'accepted'
                ELSE 'pending'
            END
        "#,
    )
    .bind(from_user_id)
    .bind(to_user_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Connected through an intro, whichever of the two asked.
pub async fn already_connected(pool: &PgPool, a: Uuid, b: Uuid) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT users_connected($1, $2)").bind(a).bind(b).fetch_one(pool).await
}

pub async fn mark_connect_declined_for_pair(
    pool: &PgPool,
    from_user_id: Uuid,
    to_user_id: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        UPDATE connections
        SET declined_at = NOW(), status = 'declined'
        WHERE from_user_id = $1 AND to_user_id = $2 AND connection_type = 'connect'
          AND accepted_at IS NULL
        "#,
    )
    .bind(from_user_id)
    .bind(to_user_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Sets `accepted_at` if still pending; returns `true` if this call performed the first accept
/// (caller should send Kevin warm notifications).
pub async fn try_first_accept_connect(
    pool: &PgPool,
    from_user_id: Uuid,
    to_user_id: Uuid,
) -> Result<bool, sqlx::Error> {
    let id: Option<Uuid> = sqlx::query_scalar(
        r#"
        UPDATE connections
        SET accepted_at = NOW(), status = 'accepted', declined_at = NULL
        WHERE from_user_id = $1 AND to_user_id = $2 AND connection_type = 'connect'
          AND accepted_at IS NULL
        RETURNING id
        "#,
    )
    .bind(from_user_id)
    .bind(to_user_id)
    .fetch_optional(pool)
    .await?;
    Ok(id.is_some())
}

/// Same semantics as `accept_intro`: `accepter_user_id` is the JWT user; `km_for_user_id` is
/// `kevin_matches.for_user_id` (legacy variable name `founder_id` in that handler).
pub async fn send_kevin_warm_email_for_intro_accept(
    state: &AppState,
    accepter_user_id: Uuid,
    km_for_user_id: Uuid,
) {
    // Detect which of the two users is the investor and which is the founder.
    // Don't assume accepter==investor — the new investor->founder Connect flow
    // has the founder accepting, which is the reverse of the legacy direction.
    let roles: Vec<(Uuid, String)> = match sqlx::query_as(
        "SELECT id, role::text FROM users WHERE id = ANY($1)",
    )
    .bind(vec![accepter_user_id, km_for_user_id])
    .fetch_all(&state.db)
    .await
    {
        Ok(r) => r,
        Err(_) => return,
    };
    let (investor_user_id, founder_user_id) = {
        let mut investor: Option<Uuid> = None;
        let mut founder: Option<Uuid> = None;
        for (id, role) in &roles {
            match role.as_str() {
                "INVESTOR" => investor = Some(*id),
                "STARTUP" => founder = Some(*id),
                _ => {}
            }
        }
        match (investor, founder) {
            (Some(i), Some(f)) => (i, f),
            // Legacy path or unexpected pair — fall back to the historical assumption
            // (accepter=investor, km_for_user=founder) so existing flows don't break.
            _ => (accepter_user_id, km_for_user_id),
        }
    };

    let investor_email: String = match sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(investor_user_id)
        .fetch_one(&state.db)
        .await
    {
        Ok(e) => e,
        Err(_) => return,
    };

    let firm_name: Option<String> = sqlx::query_scalar::<_, Option<String>>(
        "SELECT firm_name FROM investor_profiles WHERE user_id = $1",
    )
    .bind(investor_user_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten()
    .flatten();
    let investor_name = firm_name.unwrap_or_else(|| investor_email.clone());

    #[allow(clippy::type_complexity)]
    let investor_notif: Option<(Option<String>, Option<String>, Option<String>, Option<String>, bool, Option<String>, bool, bool)> = sqlx::query_as(
        r#"SELECT whatsapp_number, first_name, last_name, COALESCE(shared_phone, phone_number),
                  share_phone_on_intro, CASE WHEN share_linkedin_on_intro THEN linkedin_url END,
                  share_name_on_intro, share_email_on_intro
           FROM users WHERE id = $1"#,
    )
    .bind(investor_user_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();
    let (inv_wa, inv_first, inv_last, inv_phone, inv_share_phone, inv_linkedin, inv_share_name, inv_share_email) =
        investor_notif.unwrap_or((None, None, None, None, true, None, true, true));
    // Name off: the card uses the firm name (Settings > Intro sharing).
    let (inv_first, inv_last) = if inv_share_name { (inv_first, inv_last) } else { (None, None) };
    let inv_linkedin = linkedin_link(inv_linkedin.as_deref());
    // The investor's name and card go to the founder too (2026-12-16): an
    // accepted intro shares details both ways.
    let inv_person = match (inv_first.as_deref().filter(|f| !f.is_empty()), inv_last.as_deref().filter(|l| !l.is_empty())) {
        (Some(f), Some(l)) => Some(format!("{f} {l}")),
        (Some(f), None) => Some(f.to_string()),
        _ => None,
    };
    // Phone only if they share it (Settings > Intro sharing, on by default).
    let inv_card_phone = inv_wa.clone().or(inv_phone).filter(|_| inv_share_phone);
    // Email off only counts when a phone goes instead; an intro always carries one.
    let inv_shown_email: Option<String> = Some(investor_email.clone()).filter(|_| inv_share_email || inv_card_phone.is_none());
    // No firm name: the investor was named by their email; not when it's hidden.
    let investor_name = if inv_shown_email.is_none() && investor_name == investor_email {
        inv_person.clone().unwrap_or_else(|| "The investor".to_string())
    } else {
        investor_name
    };

    #[allow(clippy::type_complexity)]
    let founder: Option<(String, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, bool, Option<String>, bool, bool)> =
        sqlx::query_as(
            r#"SELECT u.email, u.telegram_id, u.whatsapp_number, p.company_name,
                    CASE WHEN u.is_basic OR u.is_pro OR p.deck_expires_at IS NULL OR p.deck_expires_at > NOW() THEN p.pitch_deck_url ELSE NULL END,
                    u.first_name, u.last_name, COALESCE(u.shared_phone, u.phone_number),
                    u.share_phone_on_intro, CASE WHEN u.share_linkedin_on_intro THEN u.linkedin_url END,
                    u.share_name_on_intro, u.share_email_on_intro
             FROM users u LEFT JOIN profiles p ON p.user_id = u.id WHERE u.id = $1"#,
        )
        .bind(founder_user_id)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();

    if let Some((f_email, f_tg, f_wa, company_name, deck_url, f_first, f_last, f_shared_phone, f_share_phone, f_linkedin, f_share_name, f_share_email)) = founder {
        let f_linkedin = linkedin_link(f_linkedin.as_deref());
        let (f_first, f_last) = if f_share_name { (f_first, f_last) } else { (None, None) };
        let company_name = company_name.filter(|c| !c.trim().is_empty());
        let person = match (f_first.as_deref(), f_last.as_deref()) {
            (Some(first), Some(last)) if !first.is_empty() && !last.is_empty() => Some(format!("{first} {last}")),
            (Some(first), _) if !first.is_empty() => Some(first.to_string()),
            _ => None,
        };
        // "your company" reads right only in the founder's own message.
        let company = company_name.clone().unwrap_or_else(|| "your company".to_string());
        let theirs = company_name.or(person.clone()).unwrap_or_else(|| "a founder on metatron".to_string());
        let founder_full_name = person.unwrap_or_else(|| theirs.clone());

        let f_subject = format!("You're connected with {}", investor_name);
        let f_html = email::intro_accepted_founder_html(&investor_name, &company, inv_shown_email.as_deref(), inv_person.as_deref(), inv_linkedin.as_deref(), inv_card_phone.as_deref());
        let mut bits: Vec<String> = vec![];
        if let Some(p) = inv_person.as_ref().filter(|p| **p != investor_name) {
            bits.push(p.clone());
        }
        if let Some(e) = inv_shown_email.as_ref() {
            bits.push(e.clone());
        }
        if let Some(phone) = inv_card_phone.as_deref() {
            bits.push(format!("+{phone}"));
        }
        let mut reach = bits.join(", ");
        if let Some(li) = inv_linkedin.as_deref() {
            reach.push_str(&format!("\nLinkedIn: {li}"));
        }
        let f_msg = format!(
            "🤝 Intro accepted: {} and {} are now connected. Reach them at: {}",
            company, investor_name, reach
        );
        let inv_full = inv_person.clone().unwrap_or_else(|| investor_name.clone());
        let inv_vcard = founder_vcard(
            &inv_full,
            inv_first.as_deref(),
            inv_last.as_deref().filter(|l| !l.is_empty() && inv_first.as_deref().is_some_and(|f| !f.is_empty())),
            &investor_name,
            inv_card_phone.as_deref(),
            inv_shown_email.as_deref(),
            inv_linkedin.as_deref(),
        );
        email::send_email_with_attachment(
            &state.http_client,
            state.resend_api_key.as_deref(),
            &state.email_from,
            &f_email,
            &f_subject,
            &f_html,
            &format!("{}.vcf", vcard_filename(&inv_full)),
            inv_vcard.as_bytes(),
        )
        .await;
        let link = format!("{}/startup/investors?mine=1", state.frontend_url);
        let t = crate::channel::Template { name: "intro_update", params: vec![investor_name.clone(), link] };
        crate::channel::alert(state, founder_user_id, &f_msg, Some(t)).await;

        let deck_msg = deck_url
            .as_deref()
            .map(|u| format!("\nDeck: {}", u))
            .unwrap_or_default();
        let inv_subject = format!("You're connected with {}", theirs);
        let card_phone: Option<String> = f_wa.clone().or(f_shared_phone).filter(|_| f_share_phone);
        let f_shown_email: Option<String> = Some(f_email.clone()).filter(|_| f_share_email || card_phone.is_none());
        let inv_html = email::intro_accepted_investor_html(
            &investor_name,
            &theirs,
            f_shown_email.as_deref(),
            Some(founder_full_name.as_str()),
            f_linkedin.as_deref(),
            card_phone.as_deref(),
            deck_url.as_deref(),
        );
        let email_line = f_shown_email.as_deref().map(|e| format!("\n\nFounder email: {e}")).unwrap_or_default();
        let inv_msg = format!(
            "✅ You're now connected with {}!{}{}\n\nGood luck!",
            theirs, email_line, deck_msg
        );
        // The founder's contact details go to the investor by email (.vcf attachment)
        // always, plus on the investor's one messaging channel. When founder and
        // investor are on the same app, that app's native contact card is used
        // (WhatsApp `contacts` / Telegram `sendContact`); across apps (WhatsApp <->
        // Telegram) a native card is the wrong app's contact, so the details go as
        // plain text instead. Phone is the founder's WhatsApp number, else the number
        // they shared via the Telegram bot, else their sign-up phone number. The
        // founder gets the investor's card by email too (above).
        let founder_on_whatsapp = f_wa.is_some();
        let founder_on_telegram = !founder_on_whatsapp && f_tg.is_some();
        let card_last = f_last.as_deref().filter(|l| !l.is_empty() && f_first.as_deref().is_some_and(|f| !f.is_empty()));
        let vcard = founder_vcard(&founder_full_name, f_first.as_deref(), card_last, &theirs, card_phone.as_deref(), f_shown_email.as_deref(), f_linkedin.as_deref());

        let mut contact_text = String::from("\n\nFounder contact:");
        if founder_full_name != theirs {
            contact_text.push_str(&format!("\n👤 {founder_full_name}"));
        }
        contact_text.push_str(&format!("\n🏢 {theirs}"));
        if let Some(e) = f_shown_email.as_deref() {
            contact_text.push_str(&format!("\n✉️ {e}"));
        }
        if let Some(phone) = card_phone.as_deref() {
            let label = if founder_on_whatsapp { "WhatsApp" } else { "Phone" };
            contact_text.push_str(&format!("\n📱 {label}: +{phone}"));
        }
        if let Some(li) = f_linkedin.as_deref() {
            contact_text.push_str(&format!("\n🔗 LinkedIn: {li}"));
        }
        let inv_msg_with_contact = format!("{inv_msg}{contact_text}");

        email::send_email_with_attachment(
            &state.http_client,
            state.resend_api_key.as_deref(),
            &state.email_from,
            &investor_email,
            &inv_subject,
            &inv_html,
            &format!("{}.vcf", vcard_filename(&founder_full_name)),
            vcard.as_bytes(),
        )
        .await;
        // Native card only on the same app: Telegram -> Telegram with a phone
        // (sendContact requires one), or WhatsApp -> WhatsApp. Otherwise the
        // details ride along in the text. The conversation keeps them always.
        let route = crate::channel::route(state, investor_user_id).await;
        let telegram_card_phone = card_phone.as_deref().filter(|_| founder_on_telegram);
        let native_card = match &route {
            Some(crate::channel::Route::Telegram(_)) => telegram_card_phone.is_some(),
            Some(crate::channel::Route::WhatsApp(_)) => founder_on_whatsapp,
            None => false,
        };
        let text = if native_card { &inv_msg } else { &inv_msg_with_contact };
        let link = format!("{}/investor/startups?mine=1", state.frontend_url);
        let t = crate::channel::Template { name: "intro_update", params: vec![theirs.clone(), link] };
        let sent = crate::channel::alert_on(state, investor_user_id, route.clone(), text, &inv_msg_with_contact, Some(t)).await;

        if let (Some(crate::channel::Route::Telegram(tg)), Some(bot), false) =
            (&route, state.telegram_bot_token.as_deref(), sent == Some(crate::channel::Sent::App))
        {
            if let Some(phone) = telegram_card_phone {
                match state
                    .http_client
                    .post(format!("https://api.telegram.org/bot{bot}/sendContact", bot = bot))
                    .json(&serde_json::json!({
                        "chat_id": tg,
                        "phone_number": format!("+{phone}"),
                        "first_name": f_first.as_deref().filter(|f| !f.is_empty()).unwrap_or(&founder_full_name),
                        "last_name": card_last.unwrap_or(""),
                        "vcard": vcard
                    }))
                    .send()
                    .await
                {
                    Ok(r) if !r.status().is_success() => {
                        let status = r.status();
                        let body = r.text().await.unwrap_or_default();
                        tracing::warn!("intro accept: telegram sendContact failed status={status} body={}", body.chars().take(300).collect::<String>());
                    }
                    Err(e) => tracing::warn!("intro accept: telegram sendContact error: {e}"),
                    _ => {}
                }
            }
        }
        // The contact card is a free-form message: only when the text went out
        // as one, so inside the 24-hour window.
        if let (Some(crate::channel::Route::WhatsApp(wa)), Some(crate::channel::Sent::WhatsApp), Some(tok), Some(pid), true) = (
            &route,
            sent,
            state.whatsapp_access_token.as_deref(),
            state.whatsapp_phone_number_id.as_deref(),
            founder_on_whatsapp,
        ) {
            let url = format!("https://graph.facebook.com/v24.0/{pid}/messages", pid = pid);
            let mut contact = serde_json::json!({
                "name": {
                    "formatted_name": founder_full_name.clone(),
                    "first_name": f_first.as_deref().filter(|f| !f.is_empty()).unwrap_or(&founder_full_name)
                },
                "org": { "company": theirs }
            });
            if let Some(e) = f_shown_email.as_deref() {
                contact["emails"] = serde_json::json!([{ "email": e, "type": "WORK" }]);
            }
            if let Some(last) = card_last {
                contact["name"]["last_name"] = serde_json::json!(last);
            }
            if let Some(phone) = card_phone.as_deref() {
                contact["phones"] = serde_json::json!([{ "phone": format!("+{phone}"), "type": "WORK", "wa_id": phone }]);
            }
            if let Some(li) = f_linkedin.as_deref() {
                contact["urls"] = serde_json::json!([{ "url": li, "type": "WORK" }]);
            }
            match state
                .http_client
                .post(&url)
                .bearer_auth(tok)
                .json(&serde_json::json!({
                    "messaging_product": "whatsapp",
                    "recipient_type": "individual",
                    "to": wa,
                    "type": "contacts",
                    "contacts": [contact]
                }))
                .send()
                .await
            {
                Ok(r) if !r.status().is_success() => {
                    let status = r.status();
                    let body = r.text().await.unwrap_or_default();
                    tracing::warn!("intro accept: whatsapp contact card failed status={status} body={}", body.chars().take(300).collect::<String>());
                }
                Err(e) => tracing::warn!("intro accept: whatsapp contact card error: {e}"),
                _ => {}
            }
        }
    }
}

/// A LinkedIn profile URL fit to share: https, on linkedin.com, else None.
fn linkedin_link(raw: Option<&str>) -> Option<String> {
    let t = raw?.trim();
    if t.is_empty() || t.chars().any(|c| c.is_whitespace() || c == '"' || c == '<' || c == '>') {
        return None;
    }
    let u = if t.starts_with("http://") || t.starts_with("https://") { t.replacen("http://", "https://", 1) } else { format!("https://{t}") };
    let host = u.trim_start_matches("https://").split('/').next().unwrap_or("").to_lowercase();
    (host == "linkedin.com" || host.ends_with(".linkedin.com")).then_some(u)
}

/// Escapes a value for a vCard 3.0 text field.
fn vcard_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(',', "\\,")
        .replace(';', "\\;")
        .replace('\n', "\\n")
}

/// Founder contact card as a vCard 3.0 — used for the email attachment and as the
/// `vcard` field of Telegram's sendContact. `phone` is digits only (no leading +).
fn founder_vcard(
    full_name: &str,
    first: Option<&str>,
    last: Option<&str>,
    company: &str,
    phone: Option<&str>,
    email: Option<&str>,
    linkedin: Option<&str>,
) -> String {
    let given = first.filter(|f| !f.is_empty()).unwrap_or(full_name);
    let mut card = format!(
        "BEGIN:VCARD\r\nVERSION:3.0\r\nN:{};{};;;\r\nFN:{}\r\nORG:{}\r\n",
        vcard_escape(last.unwrap_or("")),
        vcard_escape(given),
        vcard_escape(full_name),
        vcard_escape(company),
    );
    if let Some(e) = email {
        card.push_str(&format!("EMAIL;TYPE=WORK:{e}\r\n"));
    }
    if let Some(p) = phone {
        card.push_str(&format!("TEL;TYPE=CELL:+{p}\r\n"));
    }
    if let Some(u) = linkedin {
        card.push_str(&format!("URL:{u}\r\nX-SOCIALPROFILE;TYPE=linkedin:{u}\r\n"));
    }
    card.push_str("END:VCARD\r\n");
    card
}

/// Safe attachment filename from the founder's display name.
fn vcard_filename(full_name: &str) -> String {
    let name: String = full_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let name = name.trim_matches('_');
    if name.is_empty() { "contact".to_string() } else { name.to_string() }
}

// --- HTTP DTOs ----------------------------------------------------------------

#[derive(Deserialize)]
pub struct CreateConnectionBody {
    pub to_user_id: Uuid,
    #[serde(default)]
    pub connection_type: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct ConnectionOut {
    pub id: Uuid,
    pub to_user_id: Uuid,
    pub connection_type: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct ConnectListItem {
    pub id: Uuid,
    pub other_user_id: Uuid,
    /// Once connected, and only if they share it.
    pub other_email: Option<String>,
    pub other_role: String,
    pub firm_name: Option<String>,
    pub company_name: Option<String>,
    pub status: String,
    pub requested_at: Option<DateTime<Utc>>,
    pub accepted_at: Option<DateTime<Utc>>,
    pub declined_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct ConnectListsResponse {
    pub incoming: Vec<ConnectListItem>,
    pub outgoing: Vec<ConnectListItem>,
}

#[derive(sqlx::FromRow)]
#[allow(dead_code)]
struct ConnectRow {
    id: Uuid,
    from_user_id: Uuid,
    to_user_id: Uuid,
    connection_type: String,
    status: String,
    requested_at: Option<DateTime<Utc>>,
    accepted_at: Option<DateTime<Utc>>,
    declined_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
struct ConnectSideRow {
    id: Uuid,
    from_user_id: Uuid,
    to_user_id: Uuid,
    status: String,
    requested_at: Option<DateTime<Utc>>,
    accepted_at: Option<DateTime<Utc>>,
    declined_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    other_email: Option<String>,
    other_role: String,
    firm_name: Option<String>,
    company_name: Option<String>,
}

async fn create_connection(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<CreateConnectionBody>,
) -> Result<Json<ConnectionOut>, (StatusCode, String)> {
    let u = require_user(&state, bearer.token()).await?;

    if body.to_user_id == u.id {
        return Err((StatusCode::BAD_REQUEST, "cannot connect to self".to_string()));
    }

    let type_key = body
        .connection_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    if type_key.is_none() || type_key.as_deref() == Some("connect") {
        if already_connected(&state.db, u.id, body.to_user_id).await.map_err(internal)? {
            return Err((StatusCode::CONFLICT, "You're already connected.".to_string()));
        }
        upsert_connect_request(&state.db, u.id, body.to_user_id)
            .await
            .map_err(internal)?;
        let row = sqlx::query_as::<_, ConnectionOut>(
            r#"
            SELECT id, to_user_id, connection_type, status, created_at
            FROM connections
            WHERE from_user_id = $1 AND to_user_id = $2
            "#,
        )
        .bind(u.id)
        .bind(body.to_user_id)
        .fetch_one(&state.db)
        .await
        .map_err(internal)?;
        return Ok(Json(row));
    }

    let t = type_key.unwrap();
    if !matches!(
        t.as_str(),
        "follow" | "message_request" | "intro_request"
    ) {
        return Err((
            StatusCode::BAD_REQUEST,
            "invalid connection_type".to_string(),
        ));
    }

    let status: &str = if t == "follow" { "accepted" } else { "pending" };

    let row = sqlx::query_as::<_, ConnectionOut>(
        r#"
        INSERT INTO connections (from_user_id, to_user_id, connection_type, status)
        VALUES ($1, $2, $3, $4)
        ON CONFLICT (from_user_id, to_user_id) DO UPDATE SET
            connection_type = EXCLUDED.connection_type,
            status = EXCLUDED.status
        RETURNING id, to_user_id, connection_type, status, created_at
        "#,
    )
    .bind(u.id)
    .bind(body.to_user_id)
    .bind(&t)
    .bind(status)
    .fetch_one(&state.db)
    .await
    .map_err(internal)?;

    Ok(Json(row))
}

async fn list_connect_handshakes(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<ConnectListsResponse>, (StatusCode, String)> {
    let u = require_user(&state, bearer.token()).await?;

    let incoming = load_connect_side(&state.db, u.id, true).await.map_err(internal)?;
    let outgoing = load_connect_side(&state.db, u.id, false).await.map_err(internal)?;

    Ok(Json(ConnectListsResponse { incoming, outgoing }))
}

async fn load_connect_side(
    db: &PgPool,
    user_id: Uuid,
    incoming: bool,
) -> Result<Vec<ConnectListItem>, sqlx::Error> {
    let rows: Vec<ConnectSideRow> = if incoming {
        sqlx::query_as(
            r#"
            SELECT
                c.id, c.from_user_id, c.to_user_id, c.status,
                c.requested_at, c.accepted_at, c.declined_at, c.created_at,
                CASE WHEN c.accepted_at IS NOT NULL AND COALESCE(u.share_email_on_intro, true) THEN u.email END AS other_email, u.role::text AS other_role,
                ip.firm_name, p.company_name
            FROM connections c
            INNER JOIN users u ON u.id = c.from_user_id
            LEFT JOIN investor_profiles ip ON ip.user_id = u.id
            LEFT JOIN profiles p ON p.user_id = u.id
            WHERE c.to_user_id = $1 AND c.connection_type = 'connect'
            ORDER BY c.created_at DESC
            "#,
        )
        .bind(user_id)
        .fetch_all(db)
        .await?
    } else {
        sqlx::query_as(
            r#"
            SELECT
                c.id, c.from_user_id, c.to_user_id, c.status,
                c.requested_at, c.accepted_at, c.declined_at, c.created_at,
                CASE WHEN c.accepted_at IS NOT NULL AND COALESCE(u.share_email_on_intro, true) THEN u.email END AS other_email, u.role::text AS other_role,
                ip.firm_name, p.company_name
            FROM connections c
            INNER JOIN users u ON u.id = c.to_user_id
            LEFT JOIN investor_profiles ip ON ip.user_id = u.id
            LEFT JOIN profiles p ON p.user_id = u.id
            WHERE c.from_user_id = $1 AND c.connection_type = 'connect'
            ORDER BY c.created_at DESC
            "#,
        )
        .bind(user_id)
        .fetch_all(db)
        .await?
    };

    Ok(rows
        .into_iter()
        .map(|c| ConnectListItem {
            id: c.id,
            other_user_id: if incoming {
                c.from_user_id
            } else {
                c.to_user_id
            },
            other_email: c.other_email,
            other_role: c.other_role,
            firm_name: c.firm_name,
            company_name: c.company_name,
            status: c.status,
            requested_at: c.requested_at,
            accepted_at: c.accepted_at,
            declined_at: c.declined_at,
            created_at: c.created_at,
        })
        .collect())
}

async fn accept_connection(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(conn_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let u = require_user(&state, bearer.token()).await?;

    let row: Option<ConnectRow> = sqlx::query_as(
        r#"
        SELECT id, from_user_id, to_user_id, connection_type, status,
               requested_at, accepted_at, declined_at, created_at
        FROM connections WHERE id = $1
        "#,
    )
    .bind(conn_id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?;

    let c = row.ok_or((StatusCode::NOT_FOUND, "not found".to_string()))?;
    if c.connection_type != "connect" {
        return Err((
            StatusCode::BAD_REQUEST,
            "not a connect handshake".to_string(),
        ));
    }
    if c.to_user_id != u.id {
        return Err((StatusCode::FORBIDDEN, "only recipient can accept".to_string()));
    }
    if c.accepted_at.is_some() {
        return Err((StatusCode::CONFLICT, "already accepted".to_string()));
    }

    let first = try_first_accept_connect(&state.db, c.from_user_id, c.to_user_id)
        .await
        .map_err(internal)?;
    if first {
        send_kevin_warm_email_for_intro_accept(&state, u.id, c.from_user_id).await;
    }

    Ok(Json(serde_json::json!({"ok": true})))
}

async fn decline_or_cancel_connection(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(conn_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let u = require_user(&state, bearer.token()).await?;

    let row: Option<ConnectRow> = sqlx::query_as(
        r#"
        SELECT id, from_user_id, to_user_id, connection_type, status,
               requested_at, accepted_at, declined_at, created_at
        FROM connections WHERE id = $1
        "#,
    )
    .bind(conn_id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?;

    let c = row.ok_or((StatusCode::NOT_FOUND, "not found".to_string()))?;
    if c.connection_type != "connect" {
        return Err((
            StatusCode::BAD_REQUEST,
            "not a connect handshake".to_string(),
        ));
    }
    if c.from_user_id != u.id && c.to_user_id != u.id {
        return Err((StatusCode::FORBIDDEN, "forbidden".to_string()));
    }
    if c.accepted_at.is_some() {
        return Err((
            StatusCode::CONFLICT,
            "cannot decline an accepted connection".to_string(),
        ));
    }

    sqlx::query(
        r#"
        UPDATE connections
        SET declined_at = NOW(), status = 'declined'
        WHERE id = $1 AND accepted_at IS NULL
        "#,
    )
    .bind(conn_id)
    .execute(&state.db)
    .await
    .map_err(internal)?;

    Ok(Json(serde_json::json!({"ok": true})))
}

async fn list_following_founders(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Vec<FounderPublicDto>>, (StatusCode, String)> {
    let u = require_user(&state, bearer.token()).await?;

    let rows = sqlx::query_as::<_, FounderPublicDto>(
        r#"
        SELECT
            p.user_id,
            p.company_name,
            p.one_liner,
            p.stage,
            p.sector,
            p.country::text AS country,
            CASE WHEN u.is_basic = TRUE OR u.is_pro = TRUE OR p.deck_expires_at IS NULL OR p.deck_expires_at > NOW() THEN p.pitch_deck_url ELSE NULL END AS pitch_deck_url
        FROM connections c
        INNER JOIN profiles p ON p.user_id = c.to_user_id
        INNER JOIN users u ON u.id = p.user_id AND u.role = 'STARTUP'
        WHERE c.from_user_id = $1
          AND c.connection_type = 'follow'
          AND c.status = 'accepted'
        ORDER BY c.created_at DESC
        "#,
    )
    .bind(u.id)
    .fetch_all(&state.db)
    .await
    .map_err(internal)?;

    Ok(Json(rows))
}

/// DELETE /connections/following/:user_id — stop following a startup.
async fn unfollow(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(user_id): Path<Uuid>,
) -> Result<StatusCode, (StatusCode, String)> {
    let u = require_user(&state, bearer.token()).await?;
    sqlx::query("DELETE FROM connections WHERE from_user_id = $1 AND to_user_id = $2 AND connection_type = 'follow'")
        .bind(u.id)
        .bind(user_id)
        .execute(&state.db)
        .await
        .map_err(internal)?;
    Ok(StatusCode::NO_CONTENT)
}

fn internal<E: std::fmt::Debug>(_e: E) -> (StatusCode, String) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal error".to_string(),
    )
}

#[cfg(test)]
mod linkedin_tests {
    use super::{founder_vcard, linkedin_link};

    #[test]
    fn card_follows_sharing() {
        // Phone on, email off, LinkedIn on.
        let c = founder_vcard("Jane Doe", Some("Jane"), Some("Doe"), "Acme", Some("27123456789"), None, Some("https://linkedin.com/in/jane"));
        assert!(c.contains("TEL;TYPE=CELL:+27123456789"));
        assert!(!c.contains("EMAIL"));
        assert!(c.contains("URL:https://linkedin.com/in/jane"));
        // Phone off, email on, no LinkedIn.
        let c = founder_vcard("Acme", None, None, "Acme", None, Some("jane@acme.com"), None);
        assert!(!c.contains("TEL"));
        assert!(c.contains("EMAIL;TYPE=WORK:jane@acme.com"));
        assert!(!c.contains("URL:"));
    }

    #[test]
    fn only_linkedin_profiles() {
        assert_eq!(linkedin_link(Some("linkedin.com/in/jane")).as_deref(), Some("https://linkedin.com/in/jane"));
        assert_eq!(linkedin_link(Some("http://www.linkedin.com/in/jane")).as_deref(), Some("https://www.linkedin.com/in/jane"));
        assert_eq!(linkedin_link(Some("https://evil.com/linkedin.com")), None);
        assert_eq!(linkedin_link(Some("https://linkedin.com.evil.com/in/x")), None);
        assert_eq!(linkedin_link(Some("")), None);
    }
}
