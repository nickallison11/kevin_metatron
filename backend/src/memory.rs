use pgvector::Vector;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

const MAX_TEXT_TURN_CHARS: usize = 8000;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GeminiSummarySystemInstruction {
    parts: Vec<TextPart>,
}

#[derive(Serialize)]
struct TextPart {
    text: String,
}

#[derive(Serialize)]
struct GeminiSummaryContent {
    role: String,
    parts: Vec<TextPart>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GeminiSummaryRequest {
    system_instruction: GeminiSummarySystemInstruction,
    contents: Vec<GeminiSummaryContent>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EmbedContentRequest {
    model: String,
    content: EmbedInputContent,
    output_dimensionality: i32,
}

#[derive(Serialize)]
struct EmbedInputContent {
    parts: Vec<TextPart>,
}

#[derive(Deserialize)]
struct EmbedContentResponse {
    embedding: Option<EmbeddingOut>,
}

#[derive(Deserialize)]
struct EmbeddingOut {
    values: Option<Vec<f32>>,
}

fn truncate_text(s: &str, max: usize) -> String {
    let t = s.trim();
    if t.len() <= max {
        return t.to_string();
    }
    t.chars().take(max).collect()
}

/// The summarizer answers NONE (or, ignoring that, a sentence like "No facts
/// were stated…") when the user said nothing worth keeping.
fn is_nothing_to_remember(summary: &str) -> bool {
    let t = summary
        .trim()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    t == "none"
        || t.starts_with("no facts")
        || t.starts_with("no new facts")
        || t.starts_with("nothing worth")
        || t.starts_with("no relevant")
        || t.contains("no facts were stated")
}

/// What to save: the summary; nothing when the summary says there's nothing;
/// and if summarizing failed, only the user's own words (never Kevin's reply,
/// which may be wrong; found live 2026-12-08).
fn storage_text(summary: Option<&str>, conversation: &str) -> String {
    match summary.map(str::trim) {
        Some(s) if s.is_empty() || is_nothing_to_remember(s) => String::new(),
        Some(s) => truncate_text(s, MAX_TEXT_TURN_CHARS),
        None => {
            let user_only: String = conversation
                .split("\nKevin: ")
                .next()
                .unwrap_or("")
                .to_string();
            truncate_text(&user_only, MAX_TEXT_TURN_CHARS)
        }
    }
}

/// Paid subscribers with `GEMINI_EMBEDDING_KEY` can use vector semantic memory; others use plain-text turns only.
fn semantic_memory_enabled(is_pro_subscriber: bool, embedding_key: Option<&str>) -> bool {
    is_pro_subscriber && embedding_key.is_some()
}

async fn append_text_memory_turn(db: &PgPool, user_id: Uuid, content: &str) -> Result<(), String> {
    let content = content.trim();
    if content.is_empty() {
        return Ok(());
    }

    sqlx::query(
        r#"
        INSERT INTO kevin_text_memories (user_id, content)
        VALUES ($1, $2)
        "#,
    )
    .bind(user_id)
    .bind(content)
    .execute(db)
    .await
    .map_err(|e| format!("text memory insert: {e}"))?;

    sqlx::query(
        r#"
        DELETE FROM kevin_text_memories
        WHERE user_id = $1
        AND id NOT IN (
            SELECT id FROM (
                SELECT id FROM kevin_text_memories
                WHERE user_id = $1
                ORDER BY created_at DESC
                LIMIT 10
            ) keep_ids
        )
        "#,
    )
    .bind(user_id)
    .execute(db)
    .await
    .map_err(|e| format!("text memory prune: {e}"))?;

    Ok(())
}

/// A note with the day it was written. After a week it also says that its days
/// are over: with only the date, Kevin still prepared the user for "Thursday"
/// from a note more than three weeks old (2027-01-01).
const NOTE_WITH_AGE: &str = "'(noted ' || to_char(created_at AT TIME ZONE 'UTC', 'FMDay FMDD FMMonth YYYY') || ') ' || content \
     || CASE WHEN created_at < now() - interval '7 days' \
        THEN ' [This note is ' || (now()::date - created_at::date) || ' days old. A meeting or day it mentions, like \"Thursday\", is over: it is not the meeting the user talks about now.]' \
        ELSE '' END";

async fn fetch_recent_text_memories(db: &PgPool, user_id: Uuid) -> Result<Vec<String>, String> {
    let rows: Vec<String> = sqlx::query_scalar(&format!(
        r#"
        SELECT {NOTE_WITH_AGE} FROM (
            SELECT content, created_at
            FROM kevin_text_memories
            WHERE user_id = $1
            ORDER BY created_at DESC
            LIMIT 10
        ) sub
        ORDER BY sub.created_at ASC
        "#
    ))
    .bind(user_id)
    .fetch_all(db)
    .await
    .map_err(|e| format!("text memory fetch: {e}"))?;

    Ok(rows)
}

/// Summarize then store: paid + embedding key → vector row when embedding works; otherwise (or on failure) last 10 turns in `kevin_text_memories`.
pub async fn store_memory(
    db: &PgPool,
    http: &reqwest::Client,
    gemini_api_key: &str,
    gemini_model: &str,
    embedding_key: Option<&str>,
    is_pro_subscriber: bool,
    user_id: Uuid,
    conversation: &str,
) -> Result<(), String> {
    let summary = match summarize_conversation(db, http, gemini_api_key, gemini_model, user_id, conversation).await {
        Ok(s) => Some(s),
        Err(e) => {
            tracing::warn!("memory summarize failed: {e}");
            None
        }
    };

    let to_store = storage_text(summary.as_deref(), conversation);
    if to_store.is_empty() {
        return Ok(());
    }
    let summary = summary.unwrap_or_default();

    if semantic_memory_enabled(is_pro_subscriber, embedding_key) {
        let summary_trim = summary.trim();
        if !summary_trim.is_empty() {
            if let Some(key) = embedding_key {
                match embed_text(db, http, key, user_id, summary_trim).await {
                    Ok(values) => {
                        let embedding = Vector::from(values);
                        sqlx::query(
                            r#"
                            INSERT INTO kevin_memories (user_id, content, embedding)
                            VALUES ($1, $2, $3)
                            "#,
                        )
                        .bind(user_id)
                        .bind(summary_trim.to_string())
                        .bind(embedding)
                        .execute(db)
                        .await
                        .map_err(|e| format!("store memory db: {e}"))?;
                        return Ok(());
                    }
                    Err(e) => {
                        tracing::warn!("memory embedding failed, falling back to text memory: {e}");
                    }
                }
            }
        }
    }

    append_text_memory_turn(db, user_id, &to_store).await
}

/// Semantic recall for paid + `GEMINI_EMBEDDING_KEY` when query embedding works; always merges recent plain-text turns (last 10).
pub async fn recall_memories(
    db: &PgPool,
    http: &reqwest::Client,
    embedding_key: Option<&str>,
    is_pro_subscriber: bool,
    user_id: Uuid,
    query: &str,
) -> Result<Vec<String>, String> {
    let recent = fetch_recent_text_memories(db, user_id).await?;

    if query.trim().is_empty() {
        return Ok(recent);
    }

    let mut semantic: Vec<String> = Vec::new();
    if semantic_memory_enabled(is_pro_subscriber, embedding_key) {
        if let Some(key) = embedding_key {
            match embed_text(db, http, key, user_id, query).await {
                Ok(query_embedding_values) => {
                    let query_embedding = Vector::from(query_embedding_values);
                    semantic = sqlx::query_scalar(&format!(
                        r#"
                        SELECT {NOTE_WITH_AGE}
                        FROM kevin_memories
                        WHERE user_id = $1
                        ORDER BY embedding <=> $2 ASC
                        LIMIT 5
                        "#
                    ))
                    .bind(user_id)
                    .bind(query_embedding)
                    .fetch_all(db)
                    .await
                    .map_err(|e| format!("recall memory db: {e}"))?;
                }
                Err(e) => {
                    tracing::warn!("kevin memory query embed failed (using text memory only): {e}");
                }
            }
        }
    }

    let mut out = semantic;
    out.extend(recent);
    Ok(out)
}

async fn summarize_conversation(
    db: &PgPool,
    http: &reqwest::Client,
    ai_api_key: &str,
    gemini_model: &str,
    user_id: Uuid,
    conversation: &str,
) -> Result<String, String> {
    let req = GeminiSummaryRequest {
        system_instruction: GeminiSummarySystemInstruction {
            parts: vec![TextPart {
                text: "You are Kevin memory extraction. Summarize this conversation into 2-3 concise factual bullet points worth remembering about the user, fundraising context, startup details, goals, and preferences. Only record facts the USER stated in their own messages. Never record anything the assistant (Kevin) said, suggested, drafted or claimed, such as a pitch it wrote, a description of the startup, or statements about plans or features: those may be wrong. Screenshots, photos and messages the user forwarded from another chat are about the other party in that chat: never record them as facts about the user, and never call a company 'the startup' or 'the user's startup' unless the user said it is theirs. Keep plans and done things apart: 'plans to raise $500k' is not 'raised $500k'. When the user corrects a name or spelling, record only the corrected version. If the user stated nothing new worth remembering, reply with exactly NONE and nothing else. Otherwise return plain text bullets only.".to_string(),
            }],
        },
        contents: vec![GeminiSummaryContent {
            role: "user".to_string(),
            parts: vec![TextPart {
                text: conversation.to_string(),
            }],
        }],
    };

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{gemini_model}:generateContent"
    );
    let res = http
        .post(&url)
        .query(&[("key", ai_api_key)])
        .json(&req)
        .send()
        .await
        .map_err(|e| format!("memory summarize request: {e}"))?;

    if !res.status().is_success() {
        let body = res.text().await.unwrap_or_default();
        crate::alerts::check_gemini_error(&body);
        return Err(format!("memory summarize error: {body}"));
    }

    let parsed: serde_json::Value = res
        .json()
        .await
        .map_err(|e| format!("memory summarize json: {e}"))?;

    if parsed.get("usageMetadata").is_some() {
        let usage = crate::ai::gemini_usage(&parsed);
        crate::cost::record_llm_usage(
            db,
            Some(user_id),
            None,
            None,
            "memory_summarize",
            "gemini",
            gemini_model,
            usage.input_tokens,
            usage.output_tokens,
        )
        .await;
    }

    Ok(crate::ai::gemini_text(&parsed).trim().to_string())
}

/// `gemini-embedding-001` replaces `text-embedding-004`, which Google shut
/// down 2026-01-14 — every call to the old model was silently failing.
/// `outputDimensionality: 768` keeps output compatible with the existing
/// fixed `vector(768)` `kevin_memories.embedding` column (see
/// `migrations/0005_kevin_memory.sql`), avoiding a disruptive column-width
/// migration or invalidating stored embeddings.
const EMBEDDING_MODEL: &str = "gemini-embedding-001";
const EMBEDDING_DIMENSIONS: i32 = 768;

async fn embed_text(
    db: &PgPool,
    http: &reqwest::Client,
    ai_api_key: &str,
    user_id: Uuid,
    text: &str,
) -> Result<Vec<f32>, String> {
    let req = EmbedContentRequest {
        model: format!("models/{EMBEDDING_MODEL}"),
        content: EmbedInputContent {
            parts: vec![TextPart {
                text: text.to_string(),
            }],
        },
        output_dimensionality: EMBEDDING_DIMENSIONS,
    };

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{EMBEDDING_MODEL}:embedContent"
    );
    let res = http
        .post(&url)
        .query(&[("key", ai_api_key)])
        .json(&req)
        .send()
        .await
        .map_err(|e| format!("embedding request: {e}"))?;

    if !res.status().is_success() {
        let body = res.text().await.unwrap_or_default();
        crate::alerts::check_gemini_error(&body);
        return Err(format!("embedding error: {body}"));
    }

    let parsed: EmbedContentResponse = res
        .json()
        .await
        .map_err(|e| format!("embedding json: {e}"))?;

    // embedContent doesn't return a usage/token-count field on this API, so
    // cost is estimated from input length (~4 chars/token, the standard
    // rough heuristic) rather than an exact provider-reported count.
    let estimated_tokens = (text.chars().count() as f64 / 4.0).ceil() as i32;
    crate::cost::record_llm_usage(
        db,
        Some(user_id),
        None,
        None,
        "memory_embed",
        "gemini",
        EMBEDDING_MODEL,
        estimated_tokens,
        0,
    )
    .await;

    parsed
        .embedding
        .and_then(|e| e.values)
        .ok_or_else(|| "embedding response missing values".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_none_and_no_facts() {
        assert_eq!(storage_text(Some("NONE"), "User: hi\nKevin: hello"), "");
        assert_eq!(storage_text(Some("*(No facts were stated by the user in their own messages.)*"), "x"), "");
        assert_eq!(storage_text(Some("  "), "x"), "");
    }

    #[test]
    fn keeps_real_summary() {
        assert_eq!(storage_text(Some("- Raising $1M"), "x"), "- Raising $1M");
    }

    #[test]
    fn failure_keeps_only_user_words() {
        assert_eq!(storage_text(None, "User: we're pre-seed\nKevin: You have 500 customers"), "User: we're pre-seed");
    }
}
