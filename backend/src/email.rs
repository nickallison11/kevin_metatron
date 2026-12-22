use std::sync::OnceLock;

use reqwest::Client;
use serde_json::json;

/// Production web app address. Templates and messages are written with it;
/// `localize_links` points them at this environment's `FRONTEND_URL` instead
/// (a no-op on production, where FRONTEND_URL is this same address).
pub const PROD_FRONTEND_URL: &str = "https://kevin.metatron.id";

static FRONTEND_URL: OnceLock<String> = OnceLock::new();

/// Called once at startup with `FRONTEND_URL`.
pub fn init_frontend_url(url: &str) {
    let _ = FRONTEND_URL.set(url.trim_end_matches('/').to_string());
}

/// This environment's web app address (e.g. https://dev.metatron.id on dev).
pub fn frontend_url() -> &'static str {
    FRONTEND_URL.get().map(String::as_str).unwrap_or(PROD_FRONTEND_URL)
}

/// Rewrites platform links and mentions (`https://kevin.metatron.id/...` and
/// bare `kevin.metatron.id`) to this environment's frontend.
pub fn localize_links(s: &str) -> String {
    let base = frontend_url();
    if base == PROD_FRONTEND_URL {
        return s.to_string();
    }
    let host = base.trim_start_matches("https://").trim_start_matches("http://");
    s.replace(PROD_FRONTEND_URL, base)
        .replace("kevin.metatron.id", host)
}

/// Derives a plaintext fallback from one of our own HTML templates (not a
/// general-purpose HTML parser — relies on the tag vocabulary `shell_html`
/// and friends actually emit). Keeps links readable as "label (href)" since
/// plaintext clients can't render the anchor.
fn html_to_text(html: &str) -> String {
    // The font import in `<style>` isn't text.
    let mut html = html.to_string();
    while let Some(start) = html.find("<style") {
        let end = html[start..].find("</style>").map_or(html.len(), |i| start + i + "</style>".len());
        html.replace_range(start..end, "");
    }
    let mut with_links = String::with_capacity(html.len());
    let mut rest = html.as_str();
    while let Some(a_start) = rest.find("<a ") {
        with_links.push_str(&rest[..a_start]);
        let after_a = &rest[a_start..];
        let Some(tag_end) = after_a.find('>') else {
            with_links.push_str(after_a);
            rest = "";
            break;
        };
        let open_tag = &after_a[..=tag_end];
        let href = open_tag
            .find("href=\"")
            .and_then(|i| {
                let start = i + 6;
                open_tag[start..].find('"').map(|end| &open_tag[start..start + end])
            })
            .unwrap_or("");
        let after_open = &after_a[tag_end + 1..];
        let Some(close_idx) = after_open.find("</a>") else {
            with_links.push_str(after_a);
            rest = "";
            break;
        };
        let label = &after_open[..close_idx];
        if href.is_empty() || href == label {
            with_links.push_str(label);
        } else {
            with_links.push_str(label);
            with_links.push_str(" (");
            with_links.push_str(href);
            with_links.push(')');
        }
        rest = &after_open[close_idx + 4..];
    }
    with_links.push_str(rest);

    // Table rows are label and value: "Stage: Seed". Numbered steps ("1. ") stay as they are.
    let mut normalized = with_links.replace(". </td><td", ". <td").replace("</td><td", ": <td");
    for tag in ["<br>", "<br/>", "<br />", "</p>", "</div>", "</h1>", "</h2>", "</h3>", "</li>", "</tr>"] {
        normalized = normalized.replace(tag, "\n");
    }

    let mut text = String::with_capacity(normalized.len());
    let mut in_tag = false;
    for c in normalized.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }

    let decoded = text
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");

    decoded
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub async fn send_email_with_headers(
    http_client: &Client,
    api_key: Option<&str>,
    from: &str,
    to: &str,
    subject: &str,
    html: &str,
    headers: serde_json::Value,
) -> Option<String> {
    let api_key = match api_key {
        Some(v) if !v.trim().is_empty() => v.trim(),
        _ => {
            tracing::warn!("email: RESEND_API_KEY missing; skipping email to {}", to);
            return None;
        }
    };

    if to.trim().is_empty() {
        tracing::warn!("email: empty recipient; skipping subject '{}'", subject);
        return None;
    }

    let html = &localize_links(html);
    let payload = json!({
        "from": from,
        "to": [to],
        "subject": subject,
        "html": html,
        "text": html_to_text(html),
        "headers": headers
    });

    match http_client
        .post("https://api.resend.com/emails")
        .header("Authorization", format!("Bearer {}", api_key))
        .header("Content-Type", "application/json")
        .json(&payload)
        .send()
        .await
    {
        Ok(resp) => {
            if resp.status().is_success() {
                let body: serde_json::Value = resp.json().await.unwrap_or_default();
                body.get("id").and_then(|v| v.as_str()).map(|s| s.to_string())
            } else {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                tracing::warn!(
                    "email: resend failed status={} to={} subject='{}' body={}",
                    status, to, subject,
                    body.chars().take(300).collect::<String>()
                );
                None
            }
        }
        Err(e) => {
            tracing::warn!("email: resend request error to={} subject='{}': {}", to, subject, e);
            None
        }
    }
}

pub async fn send_email(
    http_client: &Client,
    api_key: Option<&str>,
    from: &str,
    to: &str,
    subject: &str,
    html: &str,
) {
    let api_key = match api_key {
        Some(v) if !v.trim().is_empty() => v.trim(),
        _ => {
            tracing::warn!("email: RESEND_API_KEY missing; skipping email to {}", to);
            return;
        }
    };

    if to.trim().is_empty() {
        tracing::warn!("email: empty recipient; skipping subject '{}'", subject);
        return;
    }

    let html = &localize_links(html);
    let payload = json!({
        "from": from,
        "to": [to],
        "subject": subject,
        "html": html,
        "text": html_to_text(html)
    });

    match http_client
        .post("https://api.resend.com/emails")
        .header("Authorization", format!("Bearer {}", api_key))
        .header("Content-Type", "application/json")
        .json(&payload)
        .send()
        .await
    {
        Ok(resp) => {
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                tracing::warn!(
                    "email: resend failed status={} to={} subject='{}' body={}",
                    status,
                    to,
                    subject,
                    body.chars().take(300).collect::<String>()
                );
            }
        }
        Err(e) => {
            tracing::warn!(
                "email: resend request error to={} subject='{}': {}",
                to,
                subject,
                e
            );
        }
    }
}

/// Same as `send_email`, plus one file attachment (e.g. a founder's `.vcf`
/// contact card on intro accept). `content` is the raw file bytes.
pub async fn send_email_with_attachment(
    http_client: &Client,
    api_key: Option<&str>,
    from: &str,
    to: &str,
    subject: &str,
    html: &str,
    filename: &str,
    content: &[u8],
) {
    use base64::{engine::general_purpose::STANDARD, Engine as _};

    let api_key = match api_key {
        Some(v) if !v.trim().is_empty() => v.trim(),
        _ => {
            tracing::warn!("email: RESEND_API_KEY missing; skipping email to {}", to);
            return;
        }
    };

    if to.trim().is_empty() {
        tracing::warn!("email: empty recipient; skipping subject '{}'", subject);
        return;
    }

    let html = &localize_links(html);
    let payload = json!({
        "from": from,
        "to": [to],
        "subject": subject,
        "html": html,
        "text": html_to_text(html),
        "attachments": [{ "filename": filename, "content": STANDARD.encode(content) }]
    });

    match http_client
        .post("https://api.resend.com/emails")
        .header("Authorization", format!("Bearer {}", api_key))
        .header("Content-Type", "application/json")
        .json(&payload)
        .send()
        .await
    {
        Ok(resp) => {
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                tracing::warn!(
                    "email: resend failed status={} to={} subject='{}' body={}",
                    status,
                    to,
                    subject,
                    body.chars().take(300).collect::<String>()
                );
            }
        }
        Err(e) => {
            tracing::warn!(
                "email: resend request error to={} subject='{}': {}",
                to,
                subject,
                e
            );
        }
    }
}

/// A prior send only counts as evidence of deliverability once it's old
/// enough that a bounce would plausibly have been reported back by now — a
/// send from a few hundred milliseconds ago (e.g. an earlier notification in
/// the same match-generation batch) proves nothing, since Resend's bounce
/// webhook hasn't had time to fire yet. Without this, multiple notifications
/// to the same brand-new recipient in one batch would inconsistently flip
/// from plaintext to rich HTML partway through, purely due to send order.
const DELIVERABILITY_MIN_AGE_MINUTES: i64 = 15;

/// A recipient counts as known-deliverable once they have at least one prior
/// tracked send — old enough to trust — that never bounced. Brand-new
/// recipients and anyone with a bounce on record get the plaintext-only
/// version instead of rich HTML — the riskiest send is the very first one to
/// an address we have no delivery history for, so that's the one that stays
/// lightweight until there's positive evidence the address is good.
async fn is_known_deliverable(db: &sqlx::PgPool, user_id: uuid::Uuid) -> bool {
    let counts = sqlx::query_as::<_, (i64, i64)>(
        r#"SELECT COUNT(*) FILTER (WHERE sent_at < NOW() - make_interval(mins => $2)),
                  COUNT(*) FILTER (WHERE bounced_at IS NOT NULL)
           FROM email_send_log WHERE user_id = $1"#,
    )
    .bind(user_id)
    .bind(DELIVERABILITY_MIN_AGE_MINUTES as i32)
    .fetch_one(db)
    .await;

    match counts {
        Ok((old_enough, bounced)) => old_enough > 0 && bounced == 0,
        Err(_) => false,
    }
}

/// Like `send_email`, but also logs the send to `email_send_log` (recipient,
/// subject, resend_message_id, and the derived plaintext body) so a later
/// bounce webhook can find the row and — for transient bounces — retry with
/// the stored plaintext body via `send_plaintext_email`.
///
/// Sends plaintext-only, regardless of `html`, until `is_known_deliverable`
/// confirms this recipient has a clean send on record.
pub async fn send_tracked_email(
    http_client: &Client,
    api_key: Option<&str>,
    from: &str,
    to: &str,
    subject: &str,
    html: &str,
    db: &sqlx::PgPool,
    user_id: uuid::Uuid,
    email_type: &str,
) {
    let text = html_to_text(html);
    let send_rich = is_known_deliverable(db, user_id).await;

    let message_id = if send_rich {
        send_email_with_headers(http_client, api_key, from, to, subject, html, json!({})).await
    } else {
        send_plaintext_email(http_client, api_key, from, to, subject, &text).await
    };

    if let Err(e) = sqlx::query(
        r#"INSERT INTO email_send_log
            (user_id, email_type, resend_message_id, recipient_email, subject, plaintext_body, sent_as_html)
           VALUES ($1, $2, $3, $4, $5, $6, $7)"#,
    )
    .bind(user_id)
    .bind(email_type)
    .bind(message_id.as_deref())
    .bind(to)
    .bind(subject)
    .bind(&text)
    .bind(send_rich)
    .execute(db)
    .await
    {
        tracing::warn!("email_send_log insert failed for {email_type}: {e}");
    }
}

/// Sends a plaintext-only email (no `html` field at all) via Resend. Used to
/// retry a transiently-bounced rich-HTML send with a lighter version that's
/// less likely to trip the same content/size filter.
pub async fn send_plaintext_email(
    http_client: &Client,
    api_key: Option<&str>,
    from: &str,
    to: &str,
    subject: &str,
    text: &str,
) -> Option<String> {
    let api_key = match api_key {
        Some(v) if !v.trim().is_empty() => v.trim(),
        _ => {
            tracing::warn!("email: RESEND_API_KEY missing; skipping plaintext retry to {}", to);
            return None;
        }
    };

    if to.trim().is_empty() {
        tracing::warn!("email: empty recipient; skipping plaintext retry subject '{}'", subject);
        return None;
    }

    let payload = json!({
        "from": from,
        "to": [to],
        "subject": subject,
        "text": localize_links(text)
    });

    match http_client
        .post("https://api.resend.com/emails")
        .header("Authorization", format!("Bearer {}", api_key))
        .header("Content-Type", "application/json")
        .json(&payload)
        .send()
        .await
    {
        Ok(resp) => {
            if resp.status().is_success() {
                let body: serde_json::Value = resp.json().await.unwrap_or_default();
                body.get("id").and_then(|v| v.as_str()).map(|s| s.to_string())
            } else {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                tracing::warn!(
                    "email: plaintext retry failed status={} to={} subject='{}' body={}",
                    status,
                    to,
                    subject,
                    body.chars().take(300).collect::<String>()
                );
                None
            }
        }
        Err(e) => {
            tracing::warn!(
                "email: plaintext retry request error to={} subject='{}': {}",
                to,
                subject,
                e
            );
            None
        }
    }
}

/// The shared light email layout: logo, serif title, white card, footer.
pub fn shell_html(title: &str, body: &str) -> String {
    format!(
        r#"
<style>@import url(https://fonts.googleapis.com/css2?family=Geist:wght@400;600&family=Geist+Mono&family=Instrument+Serif&display=swap);</style>
<div style="margin:0;padding:0;background:#f6f4ef;color:#15151a;font-family:'Geist',Arial,Helvetica,sans-serif;">
  <div style="max-width:620px;margin:0 auto;padding:28px 20px;">
    <div style="background:#ffffff;border:1px solid #e3dfd6;border-radius:16px;padding:24px;">
      <div style="margin-bottom:18px;">
        <img src="https://metatron.id/metatron-logo.png" alt="metatron" height="42" style="display:block;height:42px;width:auto;" />
      </div>
      <h1 style="margin:0 0 14px 0;font-family:&#39;Instrument Serif&#39;,Georgia,&#39;Times New Roman&#39;,serif;font-size:30px;font-weight:400;line-height:1.15;color:#15151a;">{title}</h1>
      {body}
      <p style="margin:18px 0 0 0;font-size:12px;color:#66656e;">Questions? Reply to this email. - The metatron team</p>
    </div>
  </div>
</div>
"#
    )
}

/// The "Kevin found a strong match" proactive nudge, shared by all roles/tiers.
pub fn high_value_match_html(
    match_label: &str,
    score: i32,
    reasoning: Option<&str>,
    matches_href: &str,
) -> String {
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let reasoning_html = reasoning
        .map(|r| {
            format!(
                r#"<p style="margin:0 0 16px 0;color:#66656e;font-size:14px;line-height:1.5;">{}</p>"#,
                esc(r)
            )
        })
        .unwrap_or_default();
    shell_html(
        "Kevin found a strong match for you",
        &format!(
            r#"<p style="margin:0 0 10px 0;font-size:16px;color:#15151a;">{}</p>
<p style="margin:0 0 16px 0;"><span style="display:inline-block;background:rgba(90,74,212,0.10);color:#5a4ad4;font-family:'Geist Mono',ui-monospace,Menlo,monospace;font-size:13px;padding:4px 10px;border-radius:6px;">{}% fit</span></p>
{}
<p style="margin:0;"><a href="{}" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;padding:10px 18px;border-radius:999px;font-weight:600;font-size:14px;">View it on metatron →</a></p>"#,
            esc(match_label),
            score,
            reasoning_html,
            matches_href
        ),
    )
}

/// Internal notification when a user registers with `?invite=…` (e.g. deals inbox).
pub fn founder_invite_signup_notification_html(
    signup_email: &str,
    user_id: &str,
    role_display: &str,
    invite_code: &str,
    timestamp_iso: &str,
) -> String {
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let admin_profile_url = format!("https://kevin.metatron.id/admin/users/{user_id}");
    shell_html(
        "Invite signup",
        &format!(
            r#"<p style="margin:0 0 14px 0;font-size:14px;color:#15151a;">Someone signed up using an invite link.</p>
<table style="font-size:14px;color:#15151a;line-height:1.7;border-collapse:collapse;">
<tr><td style="padding:6px 14px 6px 0;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#66656e;vertical-align:top;white-space:nowrap;">Email</td><td>{}</td></tr>
<tr><td style="padding:6px 14px 6px 0;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#66656e;vertical-align:top;">Role</td><td>{}</td></tr>
<tr><td style="padding:6px 14px 6px 0;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#66656e;vertical-align:top;">Invite</td><td>{}</td></tr>
<tr><td style="padding:6px 14px 6px 0;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#66656e;vertical-align:top;">Time (UTC)</td><td>{}</td></tr>
</table>
<p style="margin:18px 0 0 0;font-size:14px;">
  <a href="{}" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;padding:10px 18px;border-radius:999px;font-weight:600;">View profile in admin →</a>
</p>"#,
            esc(signup_email),
            esc(role_display),
            esc(invite_code),
            esc(timestamp_iso),
            esc(&admin_profile_url),
        ),
    )
}

/// Subjects for waitlist flow — keep in sync with `metatron-landing` when that repo defines them.
pub const WAITLIST_CONFIRMATION_SUBJECT: &str = "You're on the metatron waitlist";
pub const WAITLIST_ADMIN_SUBJECT: &str = "New metatron waitlist signup";

/// `org` is a startup or a fund: the form doesn't ask which.
pub fn waitlist_confirmation_html(name: &str, org: &str) -> String {
    let step = |n: u8, text: &str| format!(
        r#"<tr><td style="padding:6px 14px 6px 0;font-size:12px;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#5a4ad4;vertical-align:top;line-height:1.6;">{n}. </td><td style="padding:6px 0;"><p style="margin:0;font-size:14px;color:#15151a;line-height:1.5;">{text}</p></td></tr>"#
    );
    let steps = [
        step(1, "I email you when it's your turn to join."),
        step(2, "You add your pitch, or what you invest in."),
        step(3, "I start finding your matches."),
    ]
    .concat();
    shell_html(
        "You're on the list",
        &format!(
            r#"<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;">Hi {name},</p>
<p style="margin:0 0 20px 0;font-size:14px;color:#15151a;line-height:1.6;">Thanks for signing up <strong>{org}</strong>. I'm Kevin, metatron's AI dealmaker. I match founders with investors, and introduce them when both sides say yes.</p>
<div style="margin:0 0 20px 0;padding:14px 18px;background:#f3f1fb;border-radius:12px;">
  <p style="margin:0 0 6px 0;font-size:11px;font-family:'Geist Mono',ui-monospace,Menlo,monospace;text-transform:uppercase;letter-spacing:0.12em;color:#66656e;">What happens next</p>
  <table style="border-collapse:collapse;">{steps}</table>
</div>
<p style="margin:0 0 20px 0;font-size:14px;color:#15151a;line-height:1.6;">Want a head start? Reply and tell us what you're raising, or what you like to invest in.</p>
<p style="margin:0;"><a href="https://metatron.id" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;padding:10px 18px;border-radius:999px;font-weight:600;font-size:14px;">See how Kevin works →</a></p>
<p style="margin:16px 0 0 0;font-size:14px;color:#66656e;">— Kevin<br/>The AI memory layer between founders and investors.</p>"#,
            name = html_escape(name),
            org = html_escape(org),
        ),
    )
}

pub fn waitlist_admin_notification_html(
    name: &str,
    startup_name: &str,
    email: &str,
    tier: &str,
    user_agent: Option<&str>,
    referrer: Option<&str>,
) -> String {
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let ua = user_agent.map(esc).unwrap_or_else(|| "—".to_string());
    let ref_html = referrer.map(esc).unwrap_or_else(|| "—".to_string());
    shell_html(
        "New waitlist signup",
        &format!(
            r#"<p style="margin:0 0 14px 0;font-size:14px;color:#15151a;">Someone submitted the landing waitlist form.</p>
<table style="font-size:14px;color:#15151a;line-height:1.7;border-collapse:collapse;">
<tr><td style="padding:6px 14px 6px 0;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#66656e;vertical-align:top;white-space:nowrap;">Name</td><td>{}</td></tr>
<tr><td style="padding:6px 14px 6px 0;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#66656e;vertical-align:top;">Startup</td><td>{}</td></tr>
<tr><td style="padding:6px 14px 6px 0;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#66656e;vertical-align:top;">Email</td><td>{}</td></tr>
<tr><td style="padding:6px 14px 6px 0;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#66656e;vertical-align:top;">Tier</td><td>{}</td></tr>
<tr><td style="padding:6px 14px 6px 0;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#66656e;vertical-align:top;">User-Agent</td><td style="word-break:break-all;">{}</td></tr>
<tr><td style="padding:6px 14px 6px 0;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#66656e;vertical-align:top;">Referrer</td><td style="word-break:break-all;">{}</td></tr>
</table>"#,
            esc(name),
            esc(startup_name),
            esc(email),
            esc(tier),
            ua,
            ref_html,
        ),
    )
}

/// `weekly_matches` is the Free plan's weekly match limit for this role.
pub fn welcome_email_html(role: &str, weekly_matches: i64) -> String {
    let free = |items: [String; 4]| {
        format!(
            r#"
<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;">Your account is ready. On the free plan:</p>
{}<p style="margin:0 0 0 0;">
  <a href="https://kevin.metatron.id" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;font-size:14px;font-weight:600;padding:12px 20px;border-radius:999px;">Open metatron</a>
</p>
"#,
            bullet_list_html(&items)
        )
    };
    let matches = |what: &str| {
        if weekly_matches == 1 {
            format!("1 {what} match a week from Kevin")
        } else {
            format!("{weekly_matches} {what} matches a week from Kevin")
        }
    };
    let messages = "Up to 20 messages a day with Kevin on WhatsApp or Telegram".to_string();
    let body = match role {
        "INVESTOR" => free([
            "Your investor profile: thesis, sectors, stages and cheque size".to_string(),
            matches("founder"),
            messages,
            "Intro requests from founders who fit your thesis".to_string(),
        ]),
        "INTERMEDIARY" => free([
            "Your connector profile".to_string(),
            "Import up to 50 contacts from your network".to_string(),
            messages,
            "Track the intros and referrals you make".to_string(),
        ]),
        _ => free([
            "Your founder profile and pitch deck, live for investors".to_string(),
            matches("investor"),
            messages,
            "Warm intros when an investor wants to meet you".to_string(),
        ]),
    };
    shell_html("Welcome to metatron", &body)
}

fn bullet_list_html(items: &[String]) -> String {
    let lis: String = items.iter().map(|i| format!("  <li>{i}</li>\n")).collect();
    format!(
        "<ul style=\"margin:0 0 14px 18px;padding:0;color:#15151a;font-size:14px;line-height:1.6;\">\n{lis}</ul>\n"
    )
}

/// Sent from billing@ when a paid plan starts. Stripe sends the receipt.
pub fn plan_started_email_html(plan_name: &str, includes: &[String], renews: &str) -> String {
    let list = bullet_list_html(includes);
    shell_html(
        &format!("Welcome to {plan_name}"),
        &format!(
            r#"
<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;">You're on metatron {plan_name}. It includes:</p>
{list}<p style="margin:0 0 16px 0;font-size:13px;color:#66656e;">Renews {renews}. Your receipt comes separately from Stripe.</p>
<p style="margin:0 0 0 0;">
  <a href="https://kevin.metatron.id" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;font-size:14px;font-weight:600;padding:12px 20px;border-radius:999px;">Open metatron</a>
</p>
"#
        ),
    )
}

/// Sent from billing@ when someone cancels; the plan runs to the period end.
pub fn plan_cancelled_email_html(plan_name: &str, until: &str, keep_url: &str) -> String {
    shell_html(
        &format!("You've cancelled {plan_name}"),
        &format!(
            r#"
<p style="margin:0 0 16px 0;font-size:14px;color:#15151a;">You keep metatron {plan_name} until {until}. After that you're on Free, and your profile, deck and matches stay.</p>
<p style="margin:0 0 0 0;">
  <a href="{keep_url}" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;font-size:14px;font-weight:600;padding:12px 20px;border-radius:999px;">Keep {plan_name}</a>
</p>
"#
        ),
    )
}

/// Sent from billing@ when a paid plan ends and the account is back on Free.
pub fn plan_ended_email_html(plan_name: &str, free_includes: &[String], resubscribe_url: &str) -> String {
    let list = bullet_list_html(free_includes);
    shell_html(
        &format!("Your {plan_name} plan has ended"),
        &format!(
            r#"
<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;">You're back on Free. Your profile, deck and matches stay. Free includes:</p>
{list}<p style="margin:0 0 0 0;">
  <a href="{resubscribe_url}" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;font-size:14px;font-weight:600;padding:12px 20px;border-radius:999px;">Resubscribe</a>
</p>
"#
        ),
    )
}

pub fn payment_failed_email_html(plan_name: &str, pay_url: &str) -> String {
    shell_html(
        &format!("Your {plan_name} renewal didn't go through"),
        &format!(
            r#"
<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;">Your card was declined when we tried to renew your {plan_name} plan. You keep {plan_name} while we retry over the next few days. Pay with another card to keep it.</p>
<p style="margin:0 0 0 0;">
  <a href="{pay_url}" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;font-size:14px;font-weight:600;padding:12px 20px;border-radius:999px;">Update payment</a>
</p>
"#
        ),
    )
}

pub fn email_changed_notice_html(new_email: &str) -> String {
    shell_html(
        "Your metatron email has been changed",
        &format!(
            r#"
<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;">This is a confirmation that your metatron account email was changed to:</p>
<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;"><strong>{new_email}</strong></p>
<p style="margin:0 0 0 0;font-size:14px;color:#15151a;">If you did not make this change, contact us immediately at <a href="mailto:hello@metatron.id" style="color:#5a4ad4;text-decoration:none;">hello@metatron.id</a>.</p>
"#
        ),
    )
}

pub fn password_changed_notice_html() -> String {
    shell_html(
        "Your metatron password was changed",
        r#"
<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;">This is a confirmation that your metatron password was changed. Other devices have been signed out.</p>
<p style="margin:0 0 0 0;font-size:14px;color:#15151a;">If you did not make this change, reset your password at <a href="https://kevin.metatron.id/auth/forgot-password" style="color:#5a4ad4;text-decoration:none;">kevin.metatron.id</a> and contact us at <a href="mailto:hello@metatron.id" style="color:#5a4ad4;text-decoration:none;">hello@metatron.id</a>.</p>
"#,
    )
}

fn password_reset_email_html(token_hex: &str) -> String {
    let reset_url = format!(
        "https://kevin.metatron.id/auth/reset-password?token={}",
        token_hex
    );
    shell_html(
        "Reset your metatron password",
        &format!(
            r#"
<p style="margin:0 0 16px 0;font-size:14px;color:#15151a;">We received a request to reset your metatron password. Use the button below to choose a new password.</p>
<p style="margin:0 0 20px 0;">
  <a href="{reset_url}" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;font-size:14px;font-weight:600;padding:12px 20px;border-radius:999px;">Reset password</a>
</p>
<p style="margin:0 0 0 0;font-size:13px;color:#66656e;">This link expires in 1 hour. If you didn't request this, ignore this email.</p>
"#,
            reset_url = reset_url,
        ),
    )
}

/// Plain-text outbound email (e.g. Kevin replies via Resend).
pub async fn send_kevin_email_reply(
    http_client: &Client,
    api_key: &str,
    from_email: &str,
    to_email: &str,
    subject: &str,
    body: &str,
) {
    let api_key = api_key.trim();
    if api_key.is_empty() {
        tracing::warn!("send_kevin_email_reply: RESEND_API_KEY missing; skipping to {}", to_email);
        return;
    }
    if to_email.trim().is_empty() {
        tracing::warn!("send_kevin_email_reply: empty recipient");
        return;
    }

    let payload = json!({
        "from": from_email,
        "to": [to_email],
        "subject": subject,
        "text": localize_links(body)
    });

    match http_client
        .post("https://api.resend.com/emails")
        .header("Authorization", format!("Bearer {}", api_key))
        .header("Content-Type", "application/json")
        .json(&payload)
        .send()
        .await
    {
        Ok(resp) => {
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                tracing::warn!(
                    "send_kevin_email_reply: resend failed status={} to={} subject='{}' body={}",
                    status,
                    to_email,
                    subject,
                    body.chars().take(300).collect::<String>()
                );
            }
        }
        Err(e) => {
            tracing::warn!(
                "send_kevin_email_reply: request error to={} subject='{}': {}",
                to_email,
                subject,
                e
            );
        }
    }
}

pub async fn send_password_reset_email(
    http_client: &Client,
    api_key: Option<&str>,
    from: &str,
    to_email: &str,
    token_hex: &str,
) {
    let html = password_reset_email_html(token_hex);
    send_email(
        http_client,
        api_key,
        from,
        to_email,
        "Reset your metatron password",
        &html,
    )
    .await;
}

fn reviewer_magic_link_email_html(link_url: &str) -> String {
    shell_html(
        "Sign in to metatron reviews",
        &format!(
            r#"
<p style="margin:0 0 16px 0;font-size:14px;color:#15151a;">Click the button below to sign in and save your startup review on metatron.</p>
<p style="margin:0 0 20px 0;">
  <a href="{link_url}" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;font-size:14px;font-weight:600;padding:12px 20px;border-radius:999px;">Sign in</a>
</p>
<p style="margin:0 0 0 0;font-size:13px;color:#66656e;">This link expires in 30 days. If you didn't request this, ignore this email.</p>
"#,
            link_url = link_url,
        ),
    )
}

pub async fn send_reviewer_magic_link_email(
    http_client: &Client,
    api_key: Option<&str>,
    from: &str,
    to_email: &str,
    link_url: &str,
) {
    let html = reviewer_magic_link_email_html(link_url);
    send_email(
        http_client,
        api_key,
        from,
        to_email,
        "Sign in to metatron reviews",
        &html,
    )
    .await;
}

fn review_verification_email_html(startup_name: &str, verify_url: &str) -> String {
    shell_html(
        "Confirm your review",
        &format!(
            r#"
<p style="margin:0 0 16px 0;font-size:14px;color:#15151a;">Please confirm the review you left for {startup_name} on metatron. Unconfirmed reviews don't count toward the public Community Score.</p>
<p style="margin:0 0 20px 0;">
  <a href="{verify_url}" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;font-size:14px;font-weight:600;padding:12px 20px;border-radius:999px;">Confirm review</a>
</p>
<p style="margin:0 0 0 0;font-size:13px;color:#66656e;">If you didn't leave this review, ignore this email and it will expire automatically.</p>
"#,
            startup_name = startup_name,
            verify_url = verify_url,
        ),
    )
}

pub async fn send_review_verification_email(
    http_client: &Client,
    api_key: Option<&str>,
    from: &str,
    to_email: &str,
    startup_name: &str,
    verify_url: &str,
) {
    let html = review_verification_email_html(startup_name, verify_url);
    send_email(
        http_client,
        api_key,
        from,
        to_email,
        "Confirm your metatron review",
        &html,
    )
    .await;
}

/// Links for an intro email to someone who isn't on metatron.
pub struct OutsideContact<'a> {
    /// The intro page: answer, then claim the profile.
    pub intro_url: &'a str,
    pub privacy_url: &'a str,
    pub block_url: &'a str,
}

/// "I'd like to meet" / "Not for us": both open the intro page, which asks
/// once more before saving (mail scanners open links).
pub fn outside_buttons(o: &OutsideContact<'_>) -> String {
    format!(
        r#"<p style="margin:20px 0 0 0;">
  <a href="{url}?answer=meet" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;padding:10px 18px;border-radius:999px;font-weight:600;font-size:14px;">I'd like to meet</a>
  <a href="{url}?answer=pass" style="display:inline-block;margin-left:8px;color:#4b3cc4;text-decoration:none;padding:10px 12px;font-weight:600;font-size:14px;">Not for us</a>
</p>"#,
        url = o.intro_url,
    )
}

/// Tells the person who asked how someone outside metatron answered.
pub fn outside_answer_html(name: &str, accepted: bool, email: Option<&str>) -> String {
    let body = match (accepted, email) {
        (true, Some(e)) => format!(
            r#"<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;"><strong>{name}</strong> would like to meet.</p>
<p style="margin:0;font-size:14px;color:#15151a;">Reach them at <a href="mailto:{e}" style="color:#4b3cc4;">{e}</a>. They have your email too.</p>"#
        ),
        _ => format!(r#"<p style="margin:0;font-size:14px;color:#15151a;"><strong>{name}</strong> passed on this one.</p>"#),
    };
    shell_html(&format!("{name} answered your intro"), &format!("{body}\n<p style=\"margin:16px 0 0 0;font-size:14px;color:#66656e;\">— Kevin</p>"))
}

/// Footer for an email to someone not on metatron: a way in, why they got
/// it and where their details came from (GDPR Art. 14), and a way to stop
/// for good.
pub fn outside_footer(requester: &str, o: &OutsideContact<'_>) -> String {
    format!(
        r#"<p style="margin:16px 0 0 0;font-size:14px;color:#15151a;"><a href="{join}" style="color:#4b3cc4;">Claim your profile on metatron →</a></p>
<p style="margin:20px 0 0 0;font-size:12px;color:#66656e;line-height:1.6;">You're getting this because {requester} asked Kevin, metatron's AI assistant, to introduce them to you. We found your contact details in public sources such as websites and business listings. metatron only uses them to pass on introductions people ask for. <a href="{privacy}" style="color:#66656e;">Privacy policy</a> · <a href="{block}" style="color:#66656e;">Don't contact me again</a></p>"#,
        join = o.intro_url,
        privacy = o.privacy_url,
        block = o.block_url,
    )
}

/// An investor on metatron asked Kevin to introduce them to a startup that
/// isn't on metatron. Sent to the startup's public company address.
pub fn intro_outside_founder_html(
    company_name: &str,
    investor_name: &str,
    investor_about: Option<&str>,
    investor_website: Option<&str>,
    reasoning: &str,
    outside: &OutsideContact<'_>,
) -> String {
    let buttons = outside_buttons(outside);
    // Who the investor is, so the startup can judge the request.
    let about = investor_about.map(str::trim).filter(|s| !s.is_empty()).map(|a| {
        format!(r#"<p style="margin:0 0 12px 0;font-size:14px;color:#66656e;line-height:1.6;">{}</p>"#, html_escape(a))
    }).unwrap_or_default();
    let site = investor_website.map(str::trim).filter(|s| s.starts_with("http")).map(|w| {
        format!(r#"<p style="margin:0 0 16px 0;font-size:14px;"><a href="{w}" style="color:#5a4ad4;text-decoration:none;">{investor_name} website →</a></p>"#)
    }).unwrap_or_default();
    let footer = outside_footer(investor_name, outside);
    shell_html(
        &format!("{investor_name} would like to meet {company_name}"),
        &format!(
            r#"
<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;">Hi {company_name} team,</p>
<p style="margin:0 0 16px 0;font-size:14px;color:#15151a;"><strong>{investor_name}</strong> found you through metatron and would like to meet.</p>
{about}
{site}
<div style="margin:0 0 20px 0;padding:14px 18px;background:#f3f1fb;border-radius:12px;">
  <p style="margin:0 0 6px 0;font-size:11px;font-family:'Geist Mono',ui-monospace,Menlo,monospace;text-transform:uppercase;letter-spacing:0.12em;color:#66656e;">Why I made this match</p>
  <p style="margin:0;font-size:14px;color:#15151a;line-height:1.6;">{reasoning}</p>
</div>

{buttons}
<p style="margin:16px 0 0 0;font-size:14px;color:#66656e;">— Kevin<br/>The AI memory layer between founders and investors.</p>
{footer}
"#
        ),
    )
}

/// A message one user asked Kevin to pass on to someone in their own list
/// (reach_out.rs).
pub struct ReachOut<'a> {
    /// Company or firm.
    pub from_name: &'a str,
    pub from_person: Option<&'a str>,
    /// What the user approved, plain text.
    pub message: &'a str,
    pub about: Option<&'a str>,
    pub facts: &'a [(&'static str, String)],
    pub website: Option<&'a str>,
    pub deck_url: Option<&'a str>,
    /// Links for someone outside metatron.
    pub outside: Option<OutsideContact<'a>>,
    /// Where a member accepts or declines.
    pub review_url: Option<&'a str>,
}

pub fn reach_out_html(r: &ReachOut<'_>) -> String {
    let name = html_escape(r.from_name);
    let sender = match r.from_person {
        Some(p) => format!("{} from {name}", html_escape(p)),
        None => name.clone(),
    };
    let message = html_escape(r.message)
        .split("\n")
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| format!(r#"<p style="margin:0 0 10px 0;font-size:14px;color:#15151a;line-height:1.6;">{l}</p>"#))
        .collect::<String>();
    let row = |k: &str, v: &str| format!(
        r#"<tr><td style="padding:6px 14px 6px 0;font-size:12px;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#66656e;white-space:nowrap;vertical-align:top;">{k}</td><td style="font-size:14px;color:#15151a;padding:6px 0;">{}</td></tr>"#,
        html_escape(v)
    );
    let mut facts = r.about.map(|a| row("About", a)).unwrap_or_default();
    for (k, v) in r.facts {
        facts.push_str(&row(k, v));
    }
    let link = |url: &str, label: &str| format!(r#"<a href="{}" style="color:#4b3cc4;margin-right:16px;">{label}</a>"#, html_escape(url));
    let mut links = r.deck_url.map(|u| link(u, "Pitch deck")).unwrap_or_default();
    if let Some(w) = r.website.map(str::trim).filter(|w| w.starts_with("https://") || w.starts_with("http://")) {
        links.push_str(&link(w, "Website"));
    }
    let buttons = match (&r.outside, r.review_url) {
        (Some(o), _) => outside_buttons(o),
        (None, Some(url)) => format!(
            r#"<p style="margin:20px 0 0 0;"><a href="{url}" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;padding:10px 18px;border-radius:999px;font-weight:600;font-size:14px;">Accept or decline</a></p>"#
        ),
        (None, None) => String::new(),
    };
    // Why they got it, where their details came from (GDPR Art. 14), how to stop.
    let footer = r.outside.as_ref().map(|o| format!(
        r#"<p style="margin:20px 0 0 0;font-size:12px;color:#66656e;line-height:1.6;">You're getting this because {name} asked metatron to contact you and gave us your details. We only use them to pass on this message and your answer. <a href="{}" style="color:#66656e;">Privacy policy</a> · <a href="{}" style="color:#66656e;">Don't contact me again</a></p>"#,
        o.privacy_url, o.block_url
    )).unwrap_or_default();
    shell_html(
        &format!("{name} would like to meet you"),
        &format!(
            r#"
<p style="margin:0 0 12px 0;font-size:14px;color:#66656e;">{sender} asked me to pass this on:</p>
<div style="margin:0 0 20px 0;padding:14px 18px 6px 18px;background:#f3f1fb;border-radius:12px;">{message}</div>
<table style="width:100%;border-collapse:collapse;margin:0 0 12px 0;">{facts}</table>
<p style="margin:0;font-size:14px;">{links}</p>
{buttons}
<p style="margin:16px 0 0 0;font-size:14px;color:#66656e;">— Kevin, metatron's AI assistant</p>
{footer}
"#
        ),
    )
    .replace("Questions? Reply to this email. - The metatron team", &format!("Sent by metatron on behalf of {name}."))
}

/// Sends one email for a user; replies go to `reply_to` when it's set. True
/// when it was accepted for sending.
pub async fn send_on_behalf(
    http_client: &Client,
    api_key: Option<&str>,
    from: &str,
    to: &str,
    subject: &str,
    html: &str,
    reply_to: Option<&str>,
) -> bool {
    let Some(api_key) = api_key.map(str::trim).filter(|k| !k.is_empty()) else {
        tracing::warn!("email: RESEND_API_KEY missing; reach-out not sent");
        return false;
    };
    let html = &localize_links(html);
    let mut payload = json!({ "from": from, "to": [to], "subject": subject, "html": html, "text": html_to_text(html) });
    if let Some(r) = reply_to {
        payload["reply_to"] = json!(r);
    }
    match http_client.post("https://api.resend.com/emails").bearer_auth(api_key).json(&payload).send().await {
        Ok(resp) if resp.status().is_success() => true,
        Ok(resp) => {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            tracing::warn!("email: reach-out failed status={status} body={}", body.chars().take(300).collect::<String>());
            false
        }
        Err(e) => {
            tracing::warn!("email: reach-out request error: {e}");
            false
        }
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// "seed" -> "Seed", "series-a" -> "Series A", "pre-seed" -> "Pre-seed".
pub fn stage_label(stage: &str) -> String {
    let k = stage.trim().to_lowercase().replace(['_', ' '], "-");
    match k.as_str() {
        "" => String::new(),
        "idea" => "Idea".into(),
        "pre-seed" => "Pre-seed".into(),
        "seed" => "Seed".into(),
        "series-a" => "Series A".into(),
        "series-b" => "Series B".into(),
        "series-c" => "Series C".into(),
        "growth" => "Growth".into(),
        _ => {
            let t = stage.trim();
            let mut c = t.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
    }
}

pub fn intro_investor_email_html(
    investor_name: &str,
    company_name: &str,
    one_liner: &str,
    stage: &str,
    sector: &str,
    reasoning: &str,
    deck_url: Option<&str>,
    outside: Option<OutsideContact<'_>>,
    review_url: Option<&str>,
) -> String {
    // Someone not on metatron: say why they got this and where their details
    // came from (GDPR Art. 14), offer a way in, and a way to stop for good.
    // Outside metatron: buttons instead of "reply", plus the footer.
    let (reply_line, outside_block) = match (&outside, review_url) {
        (Some(o), _) => (outside_buttons(o), outside_footer(company_name, o)),
        // On metatron: answer on the match page (accept shares contact
        // details both ways), like a founder answering an investor.
        (None, Some(url)) => (
            format!(
                r#"<p style="margin:0 0 16px 0;font-size:14px;color:#15151a;">{company_name} would like an intro. If you accept, Kevin shares your contact details with them, and theirs with you.</p>
<p style="margin:0;"><a href="{url}" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;padding:10px 18px;border-radius:999px;font-weight:600;font-size:14px;">Accept or decline →</a></p>"#
            ),
            String::new(),
        ),
        (None, None) => (
            r#"<p style="margin:0;font-size:14px;color:#15151a;">Reply directly to this email to connect — I've already vetted this match.</p>"#.to_string(),
            String::new(),
        ),
    };
    // The deck is a fact row, so the only buttons are the answer.
    let deck_row = match deck_url {
        Some(url) if !url.is_empty() => format!(
            r#"
  <tr><td style="padding:6px 14px 6px 0;font-size:12px;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#66656e;white-space:nowrap;vertical-align:top;">Deck</td><td style="font-size:14px;padding:6px 0;"><a href="{url}" style="color:#5a4ad4;text-decoration:none;font-weight:600;">View pitch deck →</a></td></tr>"#
        ),
        _ => String::new(),
    };

    let stage_shown = stage_label(stage);
    shell_html(
        &format!("{} — a founder Kevin thinks you should meet", company_name),
        &format!(
            r#"
<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;">Hi {investor_name},</p>
<p style="margin:0 0 16px 0;font-size:14px;color:#15151a;">I've been tracking <strong>{company_name}</strong> and I think you two should connect.</p>

<div style="margin:0 0 20px 0;padding:14px 18px;background:#f3f1fb;border-radius:12px;">
  <p style="margin:0 0 6px 0;font-size:11px;font-family:'Geist Mono',ui-monospace,Menlo,monospace;text-transform:uppercase;letter-spacing:0.12em;color:#66656e;">Why I made this match</p>
  <p style="margin:0;font-size:14px;color:#15151a;line-height:1.6;">{reasoning}</p>
</div>

<table style="width:100%;border-collapse:collapse;margin:0 0 16px 0;">
  <tr><td style="padding:6px 14px 6px 0;font-size:12px;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#66656e;white-space:nowrap;vertical-align:top;">Company</td><td style="font-size:14px;color:#15151a;padding:6px 0;">{company_name}</td></tr>
  <tr><td style="padding:6px 14px 6px 0;font-size:12px;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#66656e;white-space:nowrap;vertical-align:top;">About</td><td style="font-size:14px;color:#15151a;padding:6px 0;">{one_liner}</td></tr>
  <tr><td style="padding:6px 14px 6px 0;font-size:12px;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#66656e;white-space:nowrap;vertical-align:top;">Stage</td><td style="font-size:14px;color:#15151a;padding:6px 0;">{stage_shown}</td></tr>
  <tr><td style="padding:6px 14px 6px 0;font-size:12px;font-family:'Geist Mono',ui-monospace,Menlo,monospace;color:#66656e;white-space:nowrap;vertical-align:top;">Sector</td><td style="font-size:14px;color:#15151a;padding:6px 0;">{sector}</td></tr>{deck_row}
</table>

{reply_line}
<p style="margin:16px 0 0 0;font-size:14px;color:#66656e;">— Kevin<br/>The AI memory layer between founders and investors.</p>
{outside_block}
"#
        ),
    )
}

pub fn intro_founder_confirmation_html(
    investor_name: &str,
    company_name: &str,
    reasoning: &str,
    investor_channels: &str,
) -> String {
    let _ = company_name;
    shell_html(
        &format!("Intro requested: {}", investor_name),
        &format!(
            r#"
<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;">Your intro request to <strong>{investor_name}</strong> has been sent.</p>

<div style="margin:0 0 20px 0;padding:14px 18px;background:#f3f1fb;border-radius:12px;">
  <p style="margin:0 0 6px 0;font-size:11px;font-family:'Geist Mono',ui-monospace,Menlo,monospace;text-transform:uppercase;letter-spacing:0.12em;color:#66656e;">What Kevin told them</p>
  <p style="margin:0;font-size:14px;color:#15151a;line-height:1.6;">{reasoning}</p>
</div>

<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;">They've been notified via {investor_channels} and can accept or pass. I'll tell you as soon as they answer.</p>
<p style="margin:0 0 20px 0;font-size:14px;color:#15151a;">In the meantime, make sure your profile and pitch deck are up to date so they have everything they need.</p>

<p style="margin:0 0 24px 0;">
  <a href="https://kevin.metatron.id/startup/profile" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;padding:10px 18px;border-radius:999px;font-weight:600;font-size:14px;">Update your profile →</a>
</p>

<p style="margin:0;font-size:14px;color:#66656e;">— Kevin<br/>The AI memory layer between founders and investors.</p>
"#
        ),
    )
}

pub fn deck_viewed_html(investor_name: &str, company_name: &str) -> String {
    shell_html(
        &format!("{} viewed your pitch deck", investor_name),
        &format!(
            r#"
<p style="margin:0 0 16px 0;font-size:14px;color:#15151a;"><strong>{investor_name}</strong> just viewed your pitch deck for <strong>{company_name}</strong>.</p>

<div style="margin:0 0 20px 0;padding:14px 18px;background:#f3f1fb;border-radius:12px;">
  <p style="margin:0;font-size:14px;color:#15151a;line-height:1.6;">They're actively reviewing your raise — keep the momentum going. If they're interested, you'll hear from them via the metatron messaging centre shortly.</p>
</div>

<p style="margin:0 0 24px 0;">
  <a href="https://kevin.metatron.id/startup/investors?mine=1" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;padding:10px 18px;border-radius:999px;font-weight:600;font-size:14px;">View your matches →</a>
</p>

<p style="margin:0;font-size:14px;color:#66656e;">— Kevin<br/>The AI memory layer between founders and investors.</p>
"#
        ),
    )
}

pub fn intro_accepted_founder_html(
    investor_name: &str,
    company_name: &str,
    investor_email: Option<&str>,
    investor_person: Option<&str>,
    linkedin: Option<&str>,
    phone: Option<&str>,
) -> String {
    let phone = phone
        .map(|p| format!(r#"<p style="margin:2px 0 0 0;font-size:14px;color:#15151a;">+{p}</p>"#))
        .unwrap_or_default();
    let linkedin = linkedin
        .map(|u| format!(r#"<p style="margin:6px 0 0 0;font-size:14px;"><a href="{u}" style="color:#5a4ad4;text-decoration:none;font-weight:600;">LinkedIn profile →</a></p>"#))
        .unwrap_or_default();
    let investor_email = investor_email
        .map(|e| format!(r#"<p style="margin:0;font-size:14px;color:#15151a;">{e}</p>"#))
        .unwrap_or_default();
    let person = investor_person
        .filter(|p| !p.is_empty() && *p != investor_name)
        .map(|p| format!(r#"<p style="margin:0 0 2px 0;font-size:14px;color:#15151a;font-weight:600;">{p}</p>"#))
        .unwrap_or_default();
    shell_html(
        &format!("You're connected with {}", investor_name),
        &format!(
            r#"
<p style="margin:0 0 16px 0;font-size:14px;color:#15151a;">Intro accepted. <strong>{company_name}</strong> and <strong>{investor_name}</strong> are now connected. Here are their details.</p>

<div style="margin:0 0 20px 0;padding:14px 18px;background:#f3f1fb;border-radius:12px;">
  <p style="margin:0 0 6px 0;font-size:11px;font-family:'Geist Mono',ui-monospace,Menlo,monospace;text-transform:uppercase;letter-spacing:0.12em;color:#66656e;">Their contact</p>
  {person}{investor_email}{phone}
  {linkedin}
</div>

<p style="margin:0 0 24px 0;">
  <a href="https://kevin.metatron.id/startup/investors?mine=1" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;padding:10px 18px;border-radius:999px;font-weight:600;font-size:14px;">View investor matches →</a>
</p>

<p style="margin:0;font-size:14px;color:#66656e;">— Kevin<br/>The AI memory layer between founders and investors.</p>
"#
        ),
    )
}

pub fn intro_accepted_investor_html(
    investor_name: &str,
    company_name: &str,
    founder_email: Option<&str>,
    founder_person: Option<&str>,
    linkedin: Option<&str>,
    phone: Option<&str>,
    deck_url: Option<&str>,
) -> String {
    let phone = phone
        .map(|p| format!(r#"<p style="margin:2px 0 0 0;font-size:14px;color:#15151a;">+{p}</p>"#))
        .unwrap_or_default();
    let linkedin = linkedin
        .map(|u| format!(r#"<p style="margin:6px 0 0 0;font-size:14px;"><a href="{u}" style="color:#5a4ad4;text-decoration:none;font-weight:600;">LinkedIn profile →</a></p>"#))
        .unwrap_or_default();
    let founder_email = founder_email
        .map(|e| format!(r#"<p style="margin:0 0 2px 0;font-size:14px;color:#15151a;">{e}</p>"#))
        .unwrap_or_default();
    let person = founder_person
        .filter(|p| !p.is_empty() && *p != company_name)
        .map(|p| format!(r#"<p style="margin:0 0 2px 0;font-size:14px;color:#15151a;font-weight:600;">{p}</p>"#))
        .unwrap_or_default();
    let deck_block = match deck_url {
        Some(url) if !url.is_empty() => format!(
            r#"<p style="margin:10px 0 0 0;"><a href="{url}" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;padding:8px 16px;border-radius:999px;font-weight:600;font-size:13px;">View pitch deck →</a></p>"#
        ),
        _ => String::new(),
    };
    shell_html(
        &format!("You're connected with {}", company_name),
        &format!(
            r#"
<p style="margin:0 0 16px 0;font-size:14px;color:#15151a;">Intro accepted. <strong>{investor_name}</strong> and <strong>{company_name}</strong> are now connected. Here are the founder's details.</p>

<div style="margin:0 0 20px 0;padding:14px 18px;background:#f3f1fb;border-radius:12px;">
  <p style="margin:0 0 6px 0;font-size:11px;font-family:'Geist Mono',ui-monospace,Menlo,monospace;text-transform:uppercase;letter-spacing:0.12em;color:#66656e;">Founder contact</p>
  {person}{founder_email}{phone}
  {linkedin}
  {deck_block}
</div>

<p style="margin:0 0 24px 0;">
  <a href="https://kevin.metatron.id/investor/startups?mine=1" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;padding:10px 18px;border-radius:999px;font-weight:600;font-size:14px;">View startup matches →</a>
</p>

<p style="margin:0;font-size:14px;color:#66656e;">— Kevin<br/>The AI memory layer between founders and investors.</p>
"#
        ),
    )
}

/// To the founder when an investor asks Kevin for an intro.
pub fn intro_requested_founder_html(investor_name: &str, company_name: &str, review_url: &str) -> String {
    shell_html(
        &format!("{} would like an intro", investor_name),
        &format!(
            r#"
<p style="margin:0 0 16px 0;font-size:14px;color:#15151a;"><strong>{investor_name}</strong> would like an intro to <strong>{company_name}</strong>.</p>
<p style="margin:0 0 20px 0;font-size:14px;color:#15151a;">If you accept, Kevin shares your contact details with them, and theirs with you.</p>
<p style="margin:0 0 24px 0;">
  <a href="{review_url}" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;padding:10px 18px;border-radius:999px;font-weight:600;font-size:14px;">Review the intro →</a>
</p>
<p style="margin:0;font-size:14px;color:#66656e;">— Kevin<br/>The AI memory layer between founders and investors.</p>
"#
        ),
    )
}

/// `to_investor`: the one told is an investor whose request a founder passed on.
pub fn intro_passed_html(investor_name: &str, pass_message: &str, to_investor: bool) -> String {
    let escaped = pass_message.replace('\n', "<br>");
    let (next, link, label) = if to_investor {
        ("Kevin will keep finding startups for you.", "https://kevin.metatron.id/investor", "View your matches →")
    } else {
        ("Kevin will keep working to find the right investors for your raise.", "https://kevin.metatron.id/startup/investors?mine=1", "View your matches →")
    };
    shell_html(
        &format!("An update from {}", investor_name),
        &format!(
            r#"
<p style="margin:0 0 20px 0;font-size:14px;color:#15151a;line-height:1.7;">{escaped}</p>
<p style="margin:0 0 20px 0;font-size:14px;color:#15151a;">{next}</p>
<p style="margin:0 0 24px 0;">
  <a href="{link}" style="display:inline-block;background:#5a4ad4;color:#ffffff;text-decoration:none;padding:10px 18px;border-radius:999px;font-weight:600;font-size:14px;">{label}</a>
</p>
<p style="margin:0;font-size:14px;color:#66656e;">— Kevin<br/>The AI memory layer between founders and investors.</p>
"#
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::{html_to_text, shell_html};

    #[test]
    fn plain_text_leaves_out_the_styles() {
        let text = html_to_text(&shell_html("Hello", r#"<p>Read <a href="https://metatron.id">this</a></p>"#));
        assert!(text.starts_with("Hello"), "{text}");
        assert!(text.contains("Read this (https://metatron.id)"), "{text}");
        assert_eq!(html_to_text("<p>a</p><style>.x{}</style><p>b</p><style>.y{}"), "a\n\nb");
    }

    #[test]
    fn plain_text_separates_table_cells() {
        let table = r#"<table><tr><td>Stage</td><td style="x">Seed</td></tr><tr><td>1. </td><td><p>Join</p></td></tr></table>"#;
        assert_eq!(html_to_text(table), "Stage: Seed\n\n1. Join");
    }
}
