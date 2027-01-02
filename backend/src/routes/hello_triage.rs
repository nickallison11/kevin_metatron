//! hello@ triage (2026-12-06).
//!
//! Google Workspace copies mail for hello@metatron.id to
//! hello-triage@mail.metatron.id; Cloudflare's Email Worker posts it to
//! /kevin/inbound-email, which hands it here. Kevin skips bulk/automatic mail
//! and ignored senders, classifies the rest, and for anything that needs an
//! answer drafts a reply and emails Nick a summary with a review link. The
//! review page (signed link, no login) lets him edit and send the reply from
//! hello@ in the same thread, dismiss it, or block the sender.
//! Nick's mailbox is never read or changed.

use std::sync::Arc;

use axum::{
    extract::{Form, Path, Query, State},
    http::StatusCode,
    response::{Html, IntoResponse, Response},
    routing::get,
    Router,
};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;
use uuid::Uuid;

use crate::state::AppState;

/// Who reviews hello@ mail.
const REVIEWER: &str = "nick@metatron.id";
const MAX_BODY_CHARS: usize = 8000;

pub fn router() -> Router<Arc<AppState>> {
    Router::new().route("/:id", get(review_page).post(review_action))
}

/// True when the inbound address is the hello@ copy.
pub fn is_hello_copy(to: &str) -> bool {
    let to = to.trim().to_ascii_lowercase();
    to.starts_with("hello-triage@") || to.starts_with("hello@")
}

struct Parsed {
    from_addr: String,
    from_name: Option<String>,
    subject: String,
    body: String,
    message_id: Option<String>,
    references: Option<String>,
    automatic: bool,
}

fn parse(raw: &str, from_fallback: &str, subject_fallback: &str) -> Parsed {
    let msg = mail_parser::MessageParser::default().parse(raw.as_bytes());
    let header = |name: &str| -> Option<String> {
        msg.as_ref()
            .and_then(|m| m.header_raw(name))
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let (from_addr, from_name) = msg
        .as_ref()
        .and_then(|m| m.from())
        .and_then(|a| a.first())
        .map(|a| {
            (
                a.address().map(|s| s.to_string()),
                a.name().map(|s| s.to_string()),
            )
        })
        .unwrap_or((None, None));
    let from_addr = from_addr
        .unwrap_or_else(|| crate::routes::kevin::parse_email_address(from_fallback))
        .to_ascii_lowercase();
    let subject = msg
        .as_ref()
        .and_then(|m| m.subject())
        .map(|s| s.to_string())
        .unwrap_or_else(|| subject_fallback.to_string());
    let body = msg
        .as_ref()
        .and_then(|m| m.body_text(0))
        .map(|b| b.to_string())
        .unwrap_or_default();
    let body: String = body.chars().take(MAX_BODY_CHARS).collect();
    let message_id = msg.as_ref().and_then(|m| m.message_id()).map(|s| format!("<{s}>"));
    let references = header("References");

    // Newsletters, receipts, auto-replies and bounces don't need a person.
    let auto_submitted = header("Auto-Submitted").is_some_and(|v| !v.eq_ignore_ascii_case("no"));
    let bulk = header("List-Unsubscribe").is_some()
        || header("List-Id").is_some()
        || header("Precedence").is_some_and(|v| {
            let v = v.to_ascii_lowercase();
            v.contains("bulk") || v.contains("list") || v.contains("junk")
        })
        || header("X-Autoreply").is_some()
        || header("X-Autorespond").is_some();
    let local = from_addr.split('@').next().unwrap_or("");
    let robot = ["noreply", "no-reply", "donotreply", "do-not-reply", "mailer-daemon", "postmaster", "bounce", "notifications", "notification"]
        .iter()
        .any(|p| local.contains(p));

    Parsed {
        from_addr,
        from_name,
        subject,
        body,
        message_id,
        references,
        automatic: auto_submitted || bulk || robot,
    }
}

async fn ignored(state: &AppState, addr: &str) -> bool {
    let Some((local, domain)) = addr.split_once('@') else { return false };
    let prefix = format!("{}@{domain}", local.split('+').next().unwrap_or(local));
    sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM email_monitor_ignore_list WHERE \
         (match_type = 'email' AND pattern = $1) OR (match_type = 'prefix' AND pattern = $2) OR (match_type = 'domain' AND pattern = $3))",
    )
    .bind(addr)
    .bind(&prefix)
    .bind(domain)
    .fetch_one(&state.db)
    .await
    .unwrap_or(false)
}

const SYSTEM: &str = r#"You triage email sent to hello@metatron.id for metatron (kevin.metatron.id), a fundraising network connecting verified startup founders, investors and connectors, with Kevin, an AI assistant on WhatsApp, Telegram and the user's own AI app.

Classify the email into one category:
- founder: a startup founder or team looking to raise, be listed, or asking how metatron helps them
- investor: someone with their own capital to deploy (angel, VC, family office, fund manager)
- connector: an intermediary (deal sourcer, adviser, scout, accelerator, placement agent, broker)
- support: an existing or would-be user with a problem or question about their account, billing, login or the product
- partnership: a business proposal, press, event or collaboration request that a person should read
- other: anything else that doesn't need an answer
- spam: cold sales pitches, SEO/marketing/dev agency outreach, scams, phishing

Set needs_reply to true for founder, investor, connector, support and genuine partnership emails.

When needs_reply is true, draft a short, warm, plain-text reply (no markdown) from Kevin at metatron:
- Answer what they asked, using only facts in this prompt. Never invent features, prices, numbers or people.
- For founders, investors and connectors: invite them to sign up free at kevin.metatron.id, where Kevin matches them and they can chat with him on WhatsApp or Telegram.
- For support: acknowledge the problem clearly and say the team will look into it; ask for any detail needed (such as the email on their account).
- Facts you may use:
  - Founders can upload their pitch deck (PDF or PowerPoint) on their dashboard, or send it to Kevin on WhatsApp or Telegram. Kevin reads every deck, on every plan including Free, so he can help them and match them with investors. On Basic and Pro he also fills in their profile and pitch from it.
  - Founders choose whether investors see their deck in the directory; hidden decks can be requested by investors.
  - Every founder, on every plan including Free, gets an Angel Score on their dashboard: the score, based on what they told Kevin in their pitch and deck, and which answers are still missing. The points per area are on Basic and Pro. Never describe the Angel Score as part of Basic or Pro; mention it in its own sentence, separate from what the paid plans add, addressed to the reader, e.g. "Your dashboard also shows your Angel Score, free on every plan, and which answers are still missing."
  - Investors set their investment focus and Kevin matches them with founders who fit; strong matches are flagged.
  - Joining is free for founders, investors and connectors; paid plans (Basic, Pro) add more.
- If someone asks Kevin to review, read or give feedback on their deck by email, don't say you can't: point them to uploading it on their dashboard (or sending it on WhatsApp or Telegram) and to their Angel Score for what to improve. Kevin reading the deck is free on every plan; only filling in the profile and pitch from it is Basic and Pro, and whenever you mention that, say so in the same sentence. If they have no account, invite them to sign up first.
- Never offer a call or a meeting.
- Sign off exactly: Kevin\nmetatron
Keep it under 120 words.

Write a one-sentence summary for the reviewer.

Set auto_send to true ONLY when all of these hold:
- the category is founder, investor or connector;
- it is a routine enquiry (how metatron works, how matching works, pricing, signing up, decks, the Angel Score) that your draft answers completely using only the facts above;
- it contains no complaint, problem with an account or payment, refund, legal, privacy or data request, press or media request, partnership or business proposal, request to speak to a person, or anything personal or sensitive;
- you are confident the reply is correct and appropriate.
Otherwise set auto_send to false and a person will review it.

Return JSON: {"category": "...", "needs_reply": true|false, "auto_send": true|false, "summary": "...", "draft": "..." or null}"#;

/// Called for mail sent to the hello@ copy address.
pub async fn process(state: Arc<AppState>, from: &str, subject: &str, raw: &str) {
    let p = parse(raw, from, subject);
    if p.from_addr.ends_with("@metatron.id") || p.from_addr.ends_with("@metatrondao.io") || p.from_addr.ends_with(".metatron.id") {
        return;
    }
    if p.body.trim().is_empty() && p.subject.trim().is_empty() {
        return;
    }
    let skip_reason = if p.automatic {
        Some("automatic")
    } else if ignored(&state, &p.from_addr).await {
        Some("ignored")
    } else {
        None
    };

    let user: Option<(Uuid, String)> =
        sqlx::query_as("SELECT id, role::text FROM users WHERE LOWER(email) = LOWER($1)")
            .bind(&p.from_addr)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();

    if let Some(reason) = skip_reason {
        let _ = sqlx::query(
            "INSERT INTO hello_triage (from_addr, from_name, subject, body_text, message_id, category, status, user_id) \
             VALUES ($1, $2, $3, $4, $5, $6, 'skipped', $7) ON CONFLICT DO NOTHING",
        )
        .bind(&p.from_addr)
        .bind(&p.from_name)
        .bind(&p.subject)
        .bind(&p.body)
        .bind(&p.message_id)
        .bind(reason)
        .bind(user.as_ref().map(|u| u.0))
        .execute(&state.db)
        .await;
        return;
    }

    let Some(key) = state.ai_api_key.as_deref() else {
        tracing::warn!("hello triage: no AI key");
        return;
    };
    let account = match &user {
        Some((_, role)) => format!("The sender has a metatron account (role: {role})."),
        None => "The sender has no metatron account.".into(),
    };
    let prompt = format!(
        "{account}\nFrom: {} <{}>\nSubject: {}\n\n{}",
        p.from_name.as_deref().unwrap_or(""),
        p.from_addr,
        p.subject,
        p.body
    );
    let (v, usage) = match crate::ai::complete_json_object(&state.http_client, "gemini", key, &state.gemini_model, SYSTEM, &prompt).await {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("hello triage: classify failed: {e}");
            crate::alerts::check_gemini_error(&e);
            return;
        }
    };
    crate::cost::record_llm_usage(
        &state.db,
        user.as_ref().map(|u| u.0),
        user.as_ref().map(|u| u.1.as_str()),
        None,
        "hello_triage",
        "gemini",
        &state.gemini_model,
        usage.input_tokens,
        usage.output_tokens,
    )
    .await;

    let category = v["category"].as_str().unwrap_or("other").to_ascii_lowercase();
    let needs_reply = v["needs_reply"].as_bool().unwrap_or(false) && !matches!(category.as_str(), "spam" | "other");
    let summary = v["summary"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    let draft = v["draft"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    // Routine enquiries go out automatically; the rest wait for Nick. Never
    // auto-reply to the same address twice in a day (guards against loops
    // with auto-responders that slip past the header checks).
    let recent_auto: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM hello_triage WHERE from_addr = $1 AND status = 'auto_sent' AND created_at > NOW() - INTERVAL '24 hours')",
    )
    .bind(&p.from_addr)
    .fetch_one(&state.db)
    .await
    .unwrap_or(true);
    let auto = needs_reply
        && v["auto_send"].as_bool().unwrap_or(false)
        && matches!(category.as_str(), "founder" | "investor" | "connector")
        && draft.is_some()
        && !recent_auto;
    let status = if needs_reply { "pending" } else { "skipped" };

    let id: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO hello_triage (from_addr, from_name, subject, body_text, message_id, category, summary, draft, status, user_id) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(&p.from_addr)
    .bind(&p.from_name)
    .bind(&p.subject)
    .bind(&p.body)
    .bind(&p.message_id)
    .bind(&category)
    .bind(&summary)
    .bind(&draft)
    .bind(status)
    .bind(user.as_ref().map(|u| u.0))
    .fetch_optional(&state.db)
    .await
    .unwrap_or_else(|e| {
        tracing::error!("hello triage: insert failed: {e}");
        None
    });
    let Some(id) = id else { return }; // duplicate delivery
    if !needs_reply {
        return;
    }
    if auto {
        let text = draft.clone().unwrap_or_default();
        if send_reply(&state, &p.from_addr, &p.subject, p.message_id.as_deref(), &text).await {
            let _ = sqlx::query("UPDATE hello_triage SET status = 'auto_sent', decided_at = NOW() WHERE id = $1")
                .bind(id)
                .execute(&state.db)
                .await;
            return;
        }
        tracing::warn!("hello triage: auto-send failed for {id}; asking for review");
    }
    notify_reviewer(&state, id, &p, &category, summary.as_deref(), draft.as_deref()).await;
}

/// Sends a reply from hello@ in the sender's thread. True when Resend accepted it.
async fn send_reply(state: &AppState, to: &str, original_subject: &str, message_id: Option<&str>, text: &str) -> bool {
    let subject = if original_subject.to_ascii_lowercase().starts_with("re:") {
        original_subject.to_string()
    } else if original_subject.trim().is_empty() {
        "Re: your message".into()
    } else {
        format!("Re: {original_subject}")
    };
    let html = format!(
        "<p>{}</p>",
        esc(text.trim()).replace("\r\n", "\n").replace("\n\n", "</p><p>").replace('\n', "<br>")
    );
    let mut headers = serde_json::json!({ "Reply-To": "hello@metatron.id" });
    if let Some(mid) = message_id {
        headers["In-Reply-To"] = serde_json::json!(mid);
        headers["References"] = serde_json::json!(mid);
    }
    crate::email::send_email_with_headers(
        &state.http_client,
        state.resend_api_key.as_deref(),
        &state.account_email_from,
        to,
        &subject,
        &html,
        headers,
    )
    .await
    .is_some()
}

/// Once a day (17:00 UTC) emails Nick every reply Kevin sent on his own since
/// the last digest. Runs inside the backend; checks hourly.
pub fn start_digest_task(state: Arc<AppState>) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(60 * 20)).await;
            if chrono::Utc::now().format("%H").to_string() != "17" {
                continue;
            }
            if let Err(e) = send_digest(&state).await {
                tracing::error!("hello triage digest: {e}");
            }
        }
    });
}

async fn send_digest(state: &AppState) -> Result<(), String> {
    #[derive(sqlx::FromRow)]
    struct D {
        id: Uuid,
        from_addr: String,
        from_name: Option<String>,
        subject: String,
        category: String,
        body_text: String,
        draft: Option<String>,
    }
    let rows: Vec<D> = sqlx::query_as(
        "SELECT id, from_addr, from_name, subject, category, body_text, draft FROM hello_triage \
         WHERE status = 'auto_sent' AND digest_sent_at IS NULL ORDER BY created_at",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| e.to_string())?;
    if rows.is_empty() {
        return Ok(());
    }
    let mut html = format!("<p>Kevin replied to {} hello@ email{} on his own today.</p>", rows.len(), if rows.len() == 1 { "" } else { "s" });
    for r in &rows {
        let who = match &r.from_name {
            Some(n) => format!("{} &lt;{}&gt;", esc(n), esc(&r.from_addr)),
            None => esc(&r.from_addr),
        };
        let q: String = r.body_text.chars().take(600).collect();
        html.push_str(&format!(
            r#"<hr><p><strong>{cat}</strong> · {who}<br>{subject}</p>
<p style="color:#666;white-space:pre-wrap">{q}</p>
<p><strong>Kevin replied</strong></p>
<pre style="white-space:pre-wrap;font-family:inherit;background:#f4f4f5;padding:12px;border-radius:8px">{a}</pre>"#,
            cat = esc(&capitalise(&r.category)),
            subject = esc(&r.subject),
            q = esc(q.trim()),
            a = esc(r.draft.as_deref().unwrap_or("")),
        ));
    }
    let n = rows.len();
    crate::email::send_email(
        &state.http_client,
        state.resend_api_key.as_deref(),
        &state.email_from,
        REVIEWER,
        &format!("hello@ digest: Kevin replied to {n} email{}", if n == 1 { "" } else { "s" }),
        &html,
    )
    .await;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    sqlx::query("UPDATE hello_triage SET digest_sent_at = NOW() WHERE id = ANY($1)")
        .bind(&ids)
        .execute(&state.db)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn sig(state: &AppState, id: Uuid) -> String {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&state.encryption_key).expect("hmac key");
    m.update(format!("hello-triage:{id}").as_bytes());
    hex::encode(m.finalize().into_bytes())
}

fn sig_ok(state: &AppState, id: Uuid, t: &str) -> bool {
    let expected = sig(state, id);
    expected.len() == t.len() && expected.bytes().zip(t.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

async fn notify_reviewer(state: &AppState, id: Uuid, p: &Parsed, category: &str, summary: Option<&str>, draft: Option<&str>) {
    let link = format!("{}/hello-triage/{id}?t={}", state.public_base_url, sig(state, id));
    let who = match &p.from_name {
        Some(n) => format!("{n} &lt;{}&gt;", esc(&p.from_addr)),
        None => esc(&p.from_addr),
    };
    let html = format!(
        r#"<p><strong>{cat}</strong> · {who}<br>{subject}</p>
<p>{summary}</p>
<p><strong>Kevin's draft</strong></p>
<pre style="white-space:pre-wrap;font-family:inherit;background:#f4f4f5;padding:12px;border-radius:8px">{draft}</pre>
<p><a href="{link}" style="display:inline-block;background:#5a4ad4;color:#fff;padding:10px 18px;border-radius:999px;text-decoration:none">Review and send</a></p>
<p style="color:#888;font-size:12px">The original is in your inbox. Reply there yourself if you'd rather write it.</p>"#,
        cat = esc(&capitalise(category)),
        subject = esc(&p.subject),
        summary = esc(summary.unwrap_or("")),
        draft = esc(draft.unwrap_or("(no draft)")),
    );
    crate::email::send_email(
        &state.http_client,
        state.resend_api_key.as_deref(),
        &state.email_from,
        REVIEWER,
        &format!("hello@ · {}: {}", capitalise(category), p.subject),
        &html,
    )
    .await;
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

#[derive(Deserialize)]
struct TokenQuery {
    t: String,
}

#[derive(sqlx::FromRow)]
struct Row {
    from_addr: String,
    from_name: Option<String>,
    subject: String,
    body_text: String,
    message_id: Option<String>,
    category: String,
    summary: Option<String>,
    draft: Option<String>,
    status: String,
}

async fn load(state: &AppState, id: Uuid) -> Option<Row> {
    sqlx::query_as(
        "SELECT from_addr, from_name, subject, body_text, message_id, category, summary, draft, status FROM hello_triage WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten()
}

fn page(title: &str, inner: &str) -> Html<String> {
    Html(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="robots" content="noindex"><title>{title}</title>
<style>
:root{{--bg:#0b0b0f;--card:#15151c;--text:#ececf1;--muted:#9a9aa8;--border:#2a2a35;--accent:#6c5ce7}}
@media (prefers-color-scheme: light){{:root{{--bg:#f6f6f8;--card:#fff;--text:#16161d;--muted:#5d5d6b;--border:#e3e3ea}}}}
*{{box-sizing:border-box}}body{{margin:0;background:var(--bg);color:var(--text);font:15px/1.5 -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif}}
main{{max-width:720px;margin:0 auto;padding:24px 16px}}.card{{background:var(--card);border:1px solid var(--border);border-radius:14px;padding:18px;margin-bottom:16px}}
.muted{{color:var(--muted);font-size:13px}}.chip{{display:inline-block;border:1px solid var(--border);border-radius:99px;padding:2px 10px;font-size:12px;margin-right:6px}}
pre{{white-space:pre-wrap;font:inherit;margin:0;max-height:320px;overflow:auto}}textarea{{width:100%;min-height:220px;background:var(--bg);color:var(--text);border:1px solid var(--border);border-radius:10px;padding:12px;font:inherit}}
.row{{display:flex;flex-wrap:wrap;gap:8px;margin-top:12px}}button{{min-height:44px;border-radius:10px;border:1px solid var(--border);background:transparent;color:var(--text);padding:0 16px;font:600 14px inherit;cursor:pointer}}
button.primary{{background:var(--accent);border-color:var(--accent);color:#fff}}
</style></head><body><main>{inner}</main></body></html>"#
    ))
}

async fn review_page(State(state): State<Arc<AppState>>, Path(id): Path<Uuid>, Query(q): Query<TokenQuery>) -> Response {
    if !sig_ok(&state, id, &q.t) {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    }
    let Some(r) = load(&state, id).await else {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    };
    let from = match &r.from_name {
        Some(n) => format!("{} &lt;{}&gt;", esc(n), esc(&r.from_addr)),
        None => esc(&r.from_addr),
    };
    let actions = if r.status == "pending" {
        format!(
            r#"<form method="post" action="?t={t}">
<textarea name="draft">{draft}</textarea>
<div class="row"><button class="primary" name="action" value="send">Send from hello@</button>
<button name="action" value="dismiss">Dismiss</button>
<button name="action" value="block">Block sender</button></div></form>"#,
            t = esc(&q.t),
            draft = esc(r.draft.as_deref().unwrap_or("")),
        )
    } else {
        format!(r#"<p class="muted">Status: {}</p><pre>{}</pre>"#, esc(&r.status), esc(r.draft.as_deref().unwrap_or("")))
    };
    page(
        "hello@ review",
        &format!(
            r#"<div class="card"><span class="chip">{cat}</span><span class="muted">{from}</span>
<h2 style="margin:8px 0 4px;font-size:18px">{subject}</h2><p class="muted">{summary}</p><pre>{body}</pre></div>
<div class="card"><strong>Reply</strong>{actions}</div>"#,
            cat = esc(&capitalise(&r.category)),
            subject = esc(&r.subject),
            summary = esc(r.summary.as_deref().unwrap_or("")),
            body = esc(&r.body_text),
        ),
    )
    .into_response()
}

#[derive(Deserialize)]
struct ActionForm {
    action: String,
    draft: Option<String>,
}

async fn review_action(
    State(state): State<Arc<AppState>>,
    Path(id): Path<Uuid>,
    Query(q): Query<TokenQuery>,
    Form(f): Form<ActionForm>,
) -> Response {
    if !sig_ok(&state, id, &q.t) {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    }
    let Some(r) = load(&state, id).await else {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    };
    if r.status != "pending" {
        return page("Done", &format!(r#"<div class="card">Already {}.</div>"#, esc(&r.status))).into_response();
    }
    let done = |msg: &str| page("Done", &format!(r#"<div class="card">{msg}</div>"#)).into_response();
    match f.action.as_str() {
        "send" => {
            let text = f.draft.unwrap_or_default();
            if text.trim().is_empty() {
                return done("The reply is empty; nothing was sent.");
            }
            let sent = send_reply(&state, &r.from_addr, &r.subject, r.message_id.as_deref(), &text).await;
            if !sent {
                return done("Sending failed. Try again, or reply from your inbox.");
            }
            let _ = sqlx::query("UPDATE hello_triage SET status = 'sent', draft = $2, decided_at = NOW() WHERE id = $1")
                .bind(id)
                .bind(text.trim())
                .execute(&state.db)
                .await;
            done(&format!("Sent to {}.", esc(&r.from_addr)))
        }
        "dismiss" => {
            let _ = sqlx::query("UPDATE hello_triage SET status = 'dismissed', decided_at = NOW() WHERE id = $1")
                .bind(id)
                .execute(&state.db)
                .await;
            done("Dismissed.")
        }
        "block" => {
            let _ = sqlx::query(
                "INSERT INTO email_monitor_ignore_list (pattern, match_type, reason) VALUES ($1, 'email', 'blocked from hello@ review') \
                 ON CONFLICT DO NOTHING",
            )
            .bind(&r.from_addr)
            .execute(&state.db)
            .await;
            let _ = sqlx::query("UPDATE hello_triage SET status = 'blocked', decided_at = NOW() WHERE id = $1")
                .bind(id)
                .execute(&state.db)
                .await;
            done(&format!("Blocked {}. Kevin will skip their mail from now on.", esc(&r.from_addr)))
        }
        _ => (StatusCode::BAD_REQUEST, "Unknown action").into_response(),
    }
}
