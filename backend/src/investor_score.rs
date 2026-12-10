//! Investor Score: 0–100 for how complete an investor's profile is. Fixed
//! points per field, no AI, worked out from the profile each time it is read,
//! so it is never out of date. The investor sees the full breakdown; founders
//! on Free see only the number, Basic/Pro founders see the breakdown too.

use std::collections::HashMap;

use serde::Serialize;
use uuid::Uuid;

/// A thesis shorter than this is a line, not a thesis.
const THESIS_MIN_CHARS: usize = 150;

#[derive(Debug, Clone, Serialize)]
pub struct Part {
    pub id: &'static str,
    pub label: &'static str,
    pub points: i32,
    pub done: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct InvestorScore {
    pub score: i32,
    /// None when the viewer's plan shows the number only.
    pub parts: Option<Vec<Part>>,
}

impl InvestorScore {
    /// The number only, for founders on Free.
    pub fn summary_only(mut self) -> Self {
        self.parts = None;
        self
    }

    pub fn for_viewer(self, viewer_paid: bool) -> Self {
        if viewer_paid {
            self
        } else {
            self.summary_only()
        }
    }

    /// "+20 Thesis, +10 LinkedIn" for what is still missing.
    pub fn missing_text(&self) -> String {
        self.parts
            .iter()
            .flatten()
            .filter(|p| !p.done)
            .map(|p| format!("+{} {}", p.points, p.label))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    user_id: Uuid,
    firm_name: Option<String>,
    website: Option<String>,
    investment_thesis: Option<String>,
    bio: Option<String>,
    sectors: Option<Vec<String>>,
    stages: Option<Vec<String>>,
    ticket_size_min: Option<i64>,
    ticket_size_max: Option<i64>,
    country: Option<String>,
    logo_url: Option<String>,
    linkedin_url: Option<String>,
}

fn filled(v: &Option<String>) -> bool {
    v.as_deref().is_some_and(|s| !s.trim().is_empty())
}

fn compute(r: &Row) -> InvestorScore {
    let thesis_len = r.investment_thesis.as_deref().map(|t| t.trim().chars().count()).unwrap_or(0);
    let parts = vec![
        Part { id: "thesis", label: "Thesis (a full paragraph)", points: 20, done: thesis_len >= THESIS_MIN_CHARS },
        Part { id: "firm", label: "Firm name and website", points: 15, done: filled(&r.firm_name) && filled(&r.website) },
        Part { id: "logo", label: "Logo", points: 10, done: filled(&r.logo_url) },
        Part { id: "bio", label: "About you", points: 10, done: filled(&r.bio) },
        Part { id: "stages", label: "Stages", points: 10, done: r.stages.as_ref().is_some_and(|s| !s.is_empty()) },
        Part { id: "sectors", label: "Sectors", points: 10, done: r.sectors.as_ref().is_some_and(|s| !s.is_empty()) },
        Part {
            id: "cheque",
            label: "Cheque size",
            points: 10,
            done: r.ticket_size_min.is_some_and(|v| v > 0) || r.ticket_size_max.is_some_and(|v| v > 0),
        },
        Part { id: "linkedin", label: "LinkedIn", points: 10, done: filled(&r.linkedin_url) },
        Part { id: "country", label: "Country", points: 5, done: filled(&r.country) },
    ];
    let score = parts.iter().filter(|p| p.done).map(|p| p.points).sum::<i32>().min(100);
    InvestorScore { score, parts: Some(parts) }
}

const SQL: &str = r#"
    SELECT u.id AS user_id, ip.firm_name, ip.website, ip.investment_thesis, ip.bio,
           ip.sectors, ip.stages, ip.ticket_size_min, ip.ticket_size_max, ip.country,
           u.logo_url, u.linkedin_url
    FROM users u LEFT JOIN investor_profiles ip ON ip.user_id = u.id
    WHERE u.id = ANY($1) AND u.role = 'INVESTOR'
"#;

/// Full scores (with breakdown) for these investors; non-investors are left out.
pub async fn for_users(db: &sqlx::PgPool, ids: &[Uuid]) -> HashMap<Uuid, InvestorScore> {
    if ids.is_empty() {
        return HashMap::new();
    }
    match sqlx::query_as::<_, Row>(SQL).bind(ids).fetch_all(db).await {
        Ok(rows) => rows.iter().map(|r| (r.user_id, compute(r))).collect(),
        Err(e) => {
            tracing::error!("investor_score: {e}");
            HashMap::new()
        }
    }
}

/// Full score (with breakdown) for one investor.
pub async fn for_user(db: &sqlx::PgPool, id: Uuid) -> Option<InvestorScore> {
    for_users(db, &[id]).await.remove(&id)
}

/// Whether this user's plan shows other people's score breakdowns.
pub async fn viewer_is_paid(db: &sqlx::PgPool, viewer: Uuid) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT is_basic OR is_pro FROM users WHERE id = $1")
        .bind(viewer)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty() -> Row {
        Row {
            user_id: Uuid::nil(),
            firm_name: None,
            website: None,
            investment_thesis: None,
            bio: None,
            sectors: None,
            stages: None,
            ticket_size_min: None,
            ticket_size_max: None,
            country: None,
            logo_url: None,
            linkedin_url: None,
        }
    }

    #[test]
    fn empty_profile_scores_zero_and_full_scores_100() {
        assert_eq!(compute(&empty()).score, 0);
        let full = Row {
            firm_name: Some("VU".into()),
            website: Some("https://vu.vc".into()),
            investment_thesis: Some("x".repeat(200)),
            bio: Some("Partner".into()),
            sectors: Some(vec!["Fintech".into()]),
            stages: Some(vec!["seed".into()]),
            ticket_size_min: Some(100_000),
            ticket_size_max: None,
            country: Some("AT".into()),
            logo_url: Some("https://x/logo.png".into()),
            linkedin_url: Some("https://linkedin.com/in/x".into()),
            ..empty()
        };
        assert_eq!(compute(&full).score, 100);
    }

    #[test]
    fn short_thesis_and_firm_without_website_score_nothing() {
        let r = Row { investment_thesis: Some("We back fintech.".into()), firm_name: Some("VU".into()), ..empty() };
        let s = compute(&r);
        assert_eq!(s.score, 0);
        assert!(s.missing_text().contains("+20 Thesis"));
        assert!(s.clone().summary_only().parts.is_none());
    }
}
