use std::sync::Arc;

use sqlx::Error as SqlxError;
use uuid::Uuid;

use crate::state::AppState;

/// Shared onboarding state machine for WhatsApp and Telegram unregistered users.
/// Returns the reply string to send back to the user, with platform links
/// pointed at this environment's frontend.
pub(crate) async fn handle_messaging_onboarding(
    state: &Arc<AppState>,
    channel: &str,    // "whatsapp" or "telegram"
    channel_id: &str, // normalized phone digits or telegram_id string
    text: &str,
) -> Result<String, String> {
    if !state.registration_open {
        return Ok("Hi, I'm Kevin from metatron. We're not open for sign-ups just yet. Join the waitlist at kevin.metatron.id and we'll let you know the moment we launch.".to_string());
    }
    onboarding_reply(state, channel, channel_id, text)
        .await
        .map(|reply| crate::email::localize_links(&reply))
}

async fn onboarding_reply(
    state: &Arc<AppState>,
    channel: &str,
    channel_id: &str,
    text: &str,
) -> Result<String, String> {
    let text_lower = text.trim().to_lowercase();

    let row: Option<(String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT state, email, role FROM messaging_onboarding WHERE channel = $1 AND channel_id = $2",
    )
    .bind(channel)
    .bind(channel_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| e.to_string())?;

    match row {
        None => {
            sqlx::query(
                "INSERT INTO messaging_onboarding (channel, channel_id, state)
                 VALUES ($1, $2, 'awaiting_email')
                 ON CONFLICT (channel, channel_id) DO UPDATE
                 SET state = 'awaiting_email', email = NULL, role = NULL, user_id = NULL,
                     token = gen_random_uuid()::text,
                     token_expires_at = NOW() + INTERVAL '24 hours'",
            )
            .bind(channel)
            .bind(channel_id)
            .execute(&state.db)
            .await
            .map_err(|e| e.to_string())?;

            let channel_label = if channel == "whatsapp" { "WhatsApp" } else { "Telegram" };
            Ok(format!(
                "Hi, I'm Kevin from metatron, your AI dealmaker for founders and investors.\n\nThis {channel_label} isn't connected to a metatron account yet. Already have one? Log in at {site} and connect {channel_label} in Profile Settings. Each account uses either WhatsApp or Telegram.\n\nNew here? By signing up you agree to our Terms and Privacy Policy, including that we use what you share to improve matching for everyone: {site}/terms\n\nWhat's your email address?",
                site = crate::email::frontend_url()
            ))
        }

        Some((current_state, email, _role)) => match current_state.as_str() {
            "awaiting_email" => {
                if !text_lower.contains('@') || !text_lower.contains('.') {
                    let channel_label = if channel == "whatsapp" { "WhatsApp" } else { "Telegram" };
                    return Ok(format!(
                        "This {channel_label} isn't connected to a metatron account, so I can't see your details yet.\n\nAlready have an account? Log in at {site} and connect {channel_label} in Profile Settings. Each account uses either WhatsApp or Telegram.\n\nNew to metatron? Send me your email address to sign up.",
                        site = crate::email::frontend_url()
                    ));
                }

                let exists: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM users WHERE LOWER(email) = LOWER($1))",
                )
                .bind(&text_lower)
                .fetch_one(&state.db)
                .await
                .unwrap_or(false);

                if exists {
                    let channel_label = if channel == "whatsapp" {
                        "WhatsApp"
                    } else {
                        "Telegram"
                    };
                    return Ok(format!(
                        "An account with {} already exists. Log in at {} and connect {} in Profile Settings. Each account uses either WhatsApp or Telegram.",
                        text_lower, crate::email::frontend_url(), channel_label
                    ));
                }

                send_email_code(state, channel, channel_id, &text_lower).await?;

                Ok(format!(
                    "Thanks. I've emailed a 6-digit code to {}. Reply here with the code to confirm it's you.\n\nWrong address? Reply with \"change email\".",
                    text_lower
                ))
            }

            "awaiting_code" => {
                let email = email.ok_or_else(|| "missing email in onboarding row".to_string())?;

                if text_lower == "change email" {
                    sqlx::query(
                        "UPDATE messaging_onboarding
                         SET state = 'awaiting_email', email = NULL, email_code = NULL,
                             email_code_expires_at = NULL, email_code_attempts = 0
                         WHERE channel = $1 AND channel_id = $2",
                    )
                    .bind(channel)
                    .bind(channel_id)
                    .execute(&state.db)
                    .await
                    .map_err(|e| e.to_string())?;
                    return Ok("No problem. What's your email address?".to_string());
                }

                if text_lower == "resend" {
                    send_email_code(state, channel, channel_id, &email).await?;
                    return Ok(format!("I've sent a new code to {}.", email));
                }

                let (code, expires_ok, attempts): (Option<String>, bool, i32) = sqlx::query_as(
                    "SELECT email_code, COALESCE(email_code_expires_at > NOW(), FALSE), email_code_attempts
                     FROM messaging_onboarding WHERE channel = $1 AND channel_id = $2",
                )
                .bind(channel)
                .bind(channel_id)
                .fetch_one(&state.db)
                .await
                .map_err(|e| e.to_string())?;

                if attempts >= MAX_CODE_ATTEMPTS {
                    return Ok("Too many wrong codes. Reply with \"resend\" to get a new one.".to_string());
                }
                if !expires_ok {
                    return Ok("That code has expired. Reply with \"resend\" to get a new one.".to_string());
                }

                let entered: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
                if code.as_deref() != Some(entered.as_str()) {
                    sqlx::query(
                        "UPDATE messaging_onboarding SET email_code_attempts = email_code_attempts + 1
                         WHERE channel = $1 AND channel_id = $2",
                    )
                    .bind(channel)
                    .bind(channel_id)
                    .execute(&state.db)
                    .await
                    .map_err(|e| e.to_string())?;
                    return Ok("That code doesn't match. Please check your email and try again, or reply with \"resend\".".to_string());
                }

                sqlx::query(
                    "UPDATE messaging_onboarding
                     SET state = 'awaiting_role', email_code = NULL, email_code_expires_at = NULL
                     WHERE channel = $1 AND channel_id = $2",
                )
                .bind(channel)
                .bind(channel_id)
                .execute(&state.db)
                .await
                .map_err(|e| e.to_string())?;

                Ok("Email confirmed. Are you a founder or an investor?\nReply with founder or investor.".to_string())
            }

            "awaiting_role" => {
                let role_db = match text_lower.as_str() {
                    "founder" => "STARTUP",
                    "investor" => "INVESTOR",
                    _ => {
                        return Ok("Please reply with founder or investor.".to_string());
                    }
                };

                let email = email.ok_or_else(|| "missing email in onboarding row".to_string())?;

                let user_id = Uuid::new_v4();
                let insert_result = if channel == "whatsapp" {
                    sqlx::query(
                        "INSERT INTO users (id, email, password_hash, role, whatsapp_number, channel_connected_at)
                         VALUES ($1, $2, '', $3::user_role, $4, NOW())",
                    )
                    .bind(user_id)
                    .bind(&email)
                    .bind(role_db)
                    .bind(channel_id)
                    .execute(&state.db)
                    .await
                } else {
                    sqlx::query(
                        "INSERT INTO users (id, email, password_hash, role, telegram_id, channel_connected_at)
                         VALUES ($1, $2, '', $3::user_role, $4, NOW())",
                    )
                    .bind(user_id)
                    .bind(&email)
                    .bind(role_db)
                    .bind(channel_id)
                    .execute(&state.db)
                    .await
                };

                if let Err(e) = insert_result {
                    if let SqlxError::Database(db) = &e {
                        if db.code().as_deref() == Some("23505") {
                            return Ok(format!(
                                "An account with {} already exists. Log in at kevin.metatron.id.",
                                email
                            ));
                        }
                    }
                    return Err(e.to_string());
                }

                sqlx::query(
                    "UPDATE messaging_onboarding SET role = $1, state = 'complete', user_id = $2
                     WHERE channel = $3 AND channel_id = $4",
                )
                .bind(role_db)
                .bind(user_id)
                .bind(channel)
                .bind(channel_id)
                .execute(&state.db)
                .await
                .map_err(|e| e.to_string())?;

                // Fresh token now: the one made when the chat started may have
                // expired if the user paused sign-up for a day (found live
                // 2026-12-08: a 2-day-old Telegram chat got an expired link).
                let token: String = sqlx::query_scalar(
                    "UPDATE messaging_onboarding
                     SET token = gen_random_uuid()::text, token_expires_at = NOW() + INTERVAL '24 hours'
                     WHERE channel = $1 AND channel_id = $2
                     RETURNING token",
                )
                .bind(channel)
                .bind(channel_id)
                .fetch_one(&state.db)
                .await
                .map_err(|e| e.to_string())?;

                let channel_label = if channel == "whatsapp" {
                    "WhatsApp"
                } else {
                    "Telegram"
                };
                let link = format!("{}/messaging-signup?token={}", crate::email::frontend_url(), token);

                Ok(format!(
                    "Almost done. Click the link below to set your password — your {} is already linked.\n\n{}",
                    channel_label, link
                ))
            }

            "complete" => Ok(
                "Your account is ready. Visit kevin.metatron.id to complete your profile and start using Kevin."
                    .to_string(),
            ),

            _ => Ok("Something went wrong. Message Kevin again to start over.".to_string()),
        },
    }
}

/// Kevin's first message once a WhatsApp number is connected (by link code,
/// or the first message after a web sign-up). Built from the account itself,
/// so it shows Kevin already knows who they are: name, firm or startup, plan,
/// thesis or pitch, and their top matches. Only facts from the database, no AI.
pub(crate) async fn messaging_welcome(state: &AppState, user_id: Uuid, role: &str) -> String {
    let base = crate::email::frontend_url();

    let (first_name, is_basic, is_pro): (Option<String>, bool, bool) =
        sqlx::query_as("SELECT first_name, is_basic, is_pro FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten()
            .unwrap_or((None, false, false));
    let plan = if is_pro { "Pro" } else if is_basic { "Basic" } else { "Free" };
    let hi = match first_name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => format!("Hi {n}, Kevin here, your AI dealmaker at metatron."),
        None => "Hi, Kevin here, your AI dealmaker at metatron.".to_string(),
    };

    // Top matches, as the dashboard lists them.
    let matches = crate::routes::kevin_matches::fetch_kevin_matches_for_user(state, user_id, None)
        .await
        .unwrap_or_default();
    let top: Vec<String> = matches
        .iter()
        .filter(|m| m.intro_requested_at.is_none())
        .filter_map(|m| m.company_name.clone().or_else(|| m.firm_name.clone()))
        .filter(|n| !n.trim().is_empty())
        .take(3)
        .collect();
    let matches_line = |who: &str| -> Option<String> {
        if matches.is_empty() {
            return None;
        }
        let mut s = format!(
            "I have {} {who} for you.",
            matches.len()
        );
        if !top.is_empty() {
            s.push_str(&format!(" Top picks: {}.", top.join(", ")));
        }
        Some(s)
    };

    let mut lines: Vec<String> = Vec::new();
    match role {
        "INVESTOR" => {
            #[derive(sqlx::FromRow)]
            struct Inv {
                firm_name: Option<String>,
                investment_thesis: Option<String>,
                sectors: Option<Vec<String>>,
                stages: Option<Vec<String>>,
                ticket_size_min: Option<i64>,
                ticket_size_max: Option<i64>,
            }
            let inv: Option<Inv> = sqlx::query_as(
                "SELECT firm_name, investment_thesis, sectors, stages, ticket_size_min, ticket_size_max
                 FROM investor_profiles WHERE user_id = $1",
            )
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();

            let firm = inv.as_ref().and_then(|i| i.firm_name.clone()).filter(|f| !f.trim().is_empty());
            lines.push(match firm {
                Some(f) => format!("{hi} You're connected as {f}, on {plan}."),
                None => format!("{hi} You're connected, on {plan}."),
            });

            let mut focus: Vec<String> = Vec::new();
            if let Some(i) = &inv {
                if let Some(s) = i.sectors.as_ref().filter(|s| !s.is_empty()) {
                    let mut list = s.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
                    if s.len() > 4 {
                        list.push_str(&format!(" +{} more", s.len() - 4));
                    }
                    focus.push(list);
                }
                if let Some(s) = i.stages.as_ref().filter(|s| !s.is_empty()) {
                    focus.push(s.join(", "));
                }
                match (i.ticket_size_min, i.ticket_size_max) {
                    (Some(a), Some(b)) if a > 0 && b > 0 => focus.push(format!(
                        "${}–${} cheques",
                        crate::routes::kevin::format_check_size(a),
                        crate::routes::kevin::format_check_size(b)
                    )),
                    _ => {}
                }
            }
            let has_thesis = inv
                .as_ref()
                .and_then(|i| i.investment_thesis.as_deref())
                .is_some_and(|t| !t.trim().is_empty());

            if !focus.is_empty() {
                lines.push(format!("I'm matching you on {}.", focus.join(" · ")));
            }
            if let Some(m) = matches_line("founders") {
                lines.push(m);
            }
            if has_thesis || !focus.is_empty() {
                lines.push("Ask me about any of them, or send me a deck, photo or link to look at.".to_string());
            } else {
                lines.push(format!(
                    "Your investment thesis is still empty, so my matches are a rough guess. Add it on your dashboard and I'll sharpen them:\n{base}/investor"
                ));
            }
        }
        "STARTUP" => {
            #[derive(sqlx::FromRow)]
            struct Fdr {
                company_name: Option<String>,
                stage: Option<String>,
                sector: Option<String>,
                pitch_deck_url: Option<String>,
                deck_read: bool,
            }
            let p: Option<Fdr> = sqlx::query_as(
                "SELECT company_name, stage, sector, pitch_deck_url,
                        COALESCE(btrim(deck_text), '') <> '' AS deck_read
                 FROM profiles WHERE user_id = $1",
            )
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();
            let score: Option<i32> =
                sqlx::query_scalar("SELECT score FROM startup_scores WHERE founder_user_id = $1")
                    .bind(user_id)
                    .fetch_optional(&state.db)
                    .await
                    .ok()
                    .flatten();

            let company = p.as_ref().and_then(|p| p.company_name.clone()).filter(|c| !c.trim().is_empty());
            lines.push(match &company {
                Some(c) => format!("{hi} You're connected as {c}, on {plan}."),
                None => format!("{hi} You're connected, on {plan}."),
            });

            let mut facts: Vec<String> = Vec::new();
            if let Some(p) = &p {
                let about: Vec<String> = [p.stage.clone(), p.sector.clone()]
                    .into_iter()
                    .flatten()
                    .filter(|s| !s.trim().is_empty())
                    .collect();
                if !about.is_empty() {
                    facts.push(format!("I have you down as {}.", about.join(" · ")));
                }
            }
            if let Some(s) = score {
                facts.push(format!("Your Angel Score is {s}/100."));
            }
            if !facts.is_empty() {
                lines.push(facts.join(" "));
            }
            let has_deck = p.as_ref().is_some_and(|p| p.pitch_deck_url.is_some());
            let deck_read = p.as_ref().is_some_and(|p| p.deck_read);
            if deck_read {
                lines.push("I've read your deck.".to_string());
            } else if has_deck {
                lines.push("Your deck is uploaded, but I haven't read it yet.".to_string());
            } else {
                lines.push("No deck yet: send me the PDF here and I'll read it.".to_string());
            }
            if let Some(m) = matches_line("investors") {
                lines.push(m);
                lines.push("Ask me about any of them, or tell me who you're pitching next.".to_string());
            } else if company.is_none() {
                lines.push(format!(
                    "Add your pitch on your dashboard so I can score it and find investors who fit:\n{base}/startup"
                ));
            } else {
                lines.push("I'll message you here when I find investors who fit.".to_string());
            }
        }
        _ => {
            lines.push(format!("{hi} You're connected, on {plan}."));
            if let Some(m) = matches_line("matches") {
                lines.push(m);
            }
            lines.push("Ask me anything, or send me a deck, photo or link to look at.".to_string());
        }
    }
    lines.join("\n\n")
}

const MAX_CODE_ATTEMPTS: i32 = 5;

/// Emails a fresh 6-digit code and moves the onboarding row to `awaiting_code`.
async fn send_email_code(
    state: &Arc<AppState>,
    channel: &str,
    channel_id: &str,
    email: &str,
) -> Result<(), String> {
    let code = {
        use rand::Rng;
        format!("{:06}", rand::thread_rng().gen_range(0..1_000_000))
    };

    sqlx::query(
        "UPDATE messaging_onboarding
         SET email = $1, state = 'awaiting_code', email_code = $2,
             email_code_expires_at = NOW() + INTERVAL '15 minutes', email_code_attempts = 0
         WHERE channel = $3 AND channel_id = $4",
    )
    .bind(email)
    .bind(&code)
    .bind(channel)
    .bind(channel_id)
    .execute(&state.db)
    .await
    .map_err(|e| e.to_string())?;

    let channel_label = if channel == "whatsapp" { "WhatsApp" } else { "Telegram" };
    let html = format!(
        r#"<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;">Here's your code to finish signing up with Kevin on {channel_label}:</p>
<p style="margin:0 0 16px 0;font-family:&#39;Geist Mono&#39;,ui-monospace,Menlo,monospace;font-size:32px;font-weight:600;letter-spacing:8px;color:#15151a;">{code}</p>
<p style="margin:0;font-size:13px;color:#66656e;">Reply to Kevin with this code. It expires in 15 minutes. If you didn't ask for it, you can ignore this email.</p>"#
    );
    crate::email::send_email(
        &state.http_client,
        state.resend_api_key.as_deref(),
        &state.email_from,
        email,
        &format!("Your code: {code}"),
        &crate::email::shell_html("Finish signing up with Kevin", &html),
    )
    .await;
    Ok(())
}
