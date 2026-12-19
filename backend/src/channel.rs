//! Kevin writing first, on the user's one messaging channel (2026-12-10).
//! WhatsApp only allows free text within 24 hours of the user's last message;
//! after that it takes an approved template, or nothing is sent.

use uuid::Uuid;

use crate::state::AppState;

/// A WhatsApp template to fall back on outside the 24-hour window.
pub struct Template<'a> {
    pub name: &'a str,
    pub params: Vec<String>,
}

/// Sends `text` as Kevin on the user's channel. When it goes out as text in a
/// conversation still open (6 hours), it's saved to that conversation so
/// Kevin knows what he said when the user answers.
pub async fn kevin_says(state: &AppState, user_id: Uuid, text: &str, template: Option<Template<'_>>) {
    let r: Option<(Option<String>, Option<String>, Option<Uuid>, Option<bool>, Option<bool>)> = sqlx::query_as(
        r#"SELECT u.telegram_id, u.whatsapp_number, s.session_id,
                  s.last_message_at > now() - interval '23 hours',
                  s.last_message_at > now() - interval '6 hours'
             FROM users u LEFT JOIN kevin_messaging_sessions s ON s.user_id = u.id
            WHERE u.id = $1"#,
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();
    let Some((tg, wa, session, in_window, open)) = r else { return };
    let tg = tg.filter(|s| !s.trim().is_empty());
    let wa: Option<String> = wa
        .map(|w| w.chars().filter(|c| c.is_ascii_digit()).collect())
        .filter(|w: &String| !w.is_empty());

    let sent_text = if let (Some(tg), Some(token)) = (tg, state.telegram_bot_token.as_deref()) {
        let r = state
            .http_client
            .post(format!("https://api.telegram.org/bot{token}/sendMessage"))
            .json(&serde_json::json!({ "chat_id": tg, "text": text }))
            .send()
            .await;
        match r {
            Ok(r) if r.status().is_success() => true,
            Ok(r) => {
                tracing::warn!("kevin_says telegram {user_id}: {}", r.status());
                false
            }
            Err(e) => {
                tracing::warn!("kevin_says telegram {user_id}: {e}");
                false
            }
        }
    } else if let Some(wa) = wa {
        if in_window == Some(true) {
            match crate::routes::whatsapp::send_whatsapp_text(state, &wa, text).await {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!("kevin_says whatsapp {user_id}: {e}");
                    false
                }
            }
        } else {
            if let Some(t) = template {
                match crate::routes::whatsapp::send_whatsapp_template(state, &wa, t.name, &t.params).await {
                    Ok(()) => tracing::info!("kevin_says whatsapp {user_id}: sent template {}", t.name),
                    Err(e) => tracing::warn!("kevin_says whatsapp {user_id}: {e}"),
                }
            } else {
                tracing::info!("kevin_says whatsapp {user_id}: outside 24h window, no template, skipped");
            }
            false
        }
    } else {
        false
    };

    if let (true, Some(sid), Some(true)) = (sent_text, session, open) {
        let _ = sqlx::query(
            "INSERT INTO kevin_chat_turns (user_id, role, content, session_id) VALUES ($1, 'assistant', $2, $3)",
        )
        .bind(user_id)
        .bind(text)
        .bind(sid)
        .execute(&state.db)
        .await;
    }
}

/// Is `number` (any format) a metatron user who wrote to Kevin on WhatsApp in
/// the last 23 hours? Only then may a business message be free text.
pub async fn whatsapp_in_window(state: &AppState, number: &str) -> bool {
    let digits: String = number.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return false;
    }
    sqlx::query_scalar::<_, Option<bool>>(
        r#"SELECT bool_or(s.last_message_at > now() - interval '23 hours')
             FROM users u JOIN kevin_messaging_sessions s ON s.user_id = u.id
            WHERE regexp_replace(COALESCE(u.whatsapp_number, ''), '\D', '', 'g') = $1"#,
    )
    .bind(&digits)
    .fetch_one(&state.db)
    .await
    .ok()
    .flatten()
    .unwrap_or(false)
}

/// Template parameters can't hold newlines, tabs or long runs of spaces.
fn template_param(p: &str) -> String {
    let one_line = p.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line.chars().take(900).collect()
}

/// A notification to a WhatsApp number (user or outside contact): free text
/// inside the 24-hour window, otherwise the approved `template`, otherwise
/// nothing. Meta accepts out-of-window text and only fails it later, so the
/// window is checked here. True when WhatsApp accepted the message.
pub async fn whatsapp_notify(state: &AppState, number: &str, text: &str, template: Option<Template<'_>>) -> bool {
    let to: String = number.chars().filter(|c| c.is_ascii_digit()).collect();
    if to.is_empty() {
        return false;
    }
    if whatsapp_in_window(state, &to).await {
        return match crate::routes::whatsapp::send_whatsapp_text(state, &to, text).await {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("whatsapp_notify text: {e}");
                false
            }
        };
    }
    let Some(t) = template else {
        tracing::info!("whatsapp_notify: outside 24h window, no template, skipped");
        return false;
    };
    let params: Vec<String> = t.params.iter().map(|p| template_param(p)).collect();
    match crate::routes::whatsapp::send_whatsapp_template(state, &to, t.name, &params).await {
        Ok(()) => {
            tracing::info!("whatsapp_notify: sent template {}", t.name);
            true
        }
        Err(e) => {
            tracing::warn!("whatsapp_notify: {e}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn template_params_are_one_line() {
        assert_eq!(super::template_param("Why:\n\nGood  fit\tnow"), "Why: Good fit now");
    }
}
