//! AI budget per paid account (2026-12-11). Basic and Pro may spend at most
//! 30% of what their payment netted (after tax and Stripe's fee) on AI and
//! data (was 50% until prices doubled, 2026-12-16), so every paid account
//! keeps at least a 70% margin on these costs. There is no
//! message count for paid plans: as the month's budget is used, Kevin steps
//! down to cheaper models, and once it is gone he answers on Flash-Lite with
//! Free's daily allowance and points the user to connecting their own AI
//! (MCP), which costs us almost nothing.
//!
//! Spend is everything in `llm_usage` for the user since the budget month
//! started: chat, deck reading, matching, transcription and voice (TTS).

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::state::AppState;

/// Share of the net payment that may go on AI.
const BUDGET_SHARE: f64 = 0.3;
/// Monthly budget in USD when a paid account has no current invoice
/// (accounts set up by hand): 30% of the US price, less ~10% for fees.
const FALLBACK_BASIC_USD: f64 = 5.40;
const FALLBACK_PRO_USD: f64 = 10.80;
/// Older invoices without a recorded net amount: assume ~10% went to tax and fees.
const NET_ESTIMATE: f64 = 0.9;

/// What Kevin may use, by share of the month's budget already spent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Under 60%: the plan's full models.
    Full,
    /// 60–85%: one step down (Opus → Sonnet, Sonnet → Haiku).
    StepDown,
    /// 85–100%: Flash-Lite only.
    Cheap,
    /// Spent: Flash-Lite with Free's daily allowance.
    Exhausted,
}

#[derive(Debug, Clone)]
pub struct Budget {
    pub budget_usd: f64,
    pub spent_usd: f64,
    pub month_start: DateTime<Utc>,
    pub month_end: DateTime<Utc>,
}

impl Budget {
    pub fn used(&self) -> f64 {
        if self.budget_usd <= 0.0 { 1.0 } else { self.spent_usd / self.budget_usd }
    }

    pub fn level(&self) -> Level {
        level_for(self.used())
    }

    /// Whether a call estimated at `estimate_usd` still fits in the budget.
    pub fn fits(&self, estimate_usd: f64) -> bool {
        self.spent_usd + estimate_usd <= self.budget_usd
    }

    /// Whole percent used, capped at 100, for the usage meter.
    pub fn percent(&self) -> u8 {
        (self.used() * 100.0).round().clamp(0.0, 100.0) as u8
    }
}

fn level_for(used: f64) -> Level {
    if used >= 1.0 {
        Level::Exhausted
    } else if used >= 0.85 {
        Level::Cheap
    } else if used >= 0.60 {
        Level::StepDown
    } else {
        Level::Full
    }
}

fn env_f64(name: &str, default: f64) -> f64 {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok()).filter(|v: &f64| *v > 0.0).unwrap_or(default)
}

/// An amount in USD. AI costs are in USD; payments settle in EUR or USD.
/// EUR counts 1:1 unless AI_BUDGET_USD_PER_EUR is set: the euro is worth more
/// than the dollar, so 1:1 slightly understates the budget (the safe side).
pub fn to_usd(amount: f64, currency: &str) -> Option<f64> {
    match currency.to_ascii_uppercase().as_str() {
        "USD" => Some(amount),
        "EUR" => Some(amount * env_f64("AI_BUDGET_USD_PER_EUR", 1.0)),
        "ZAR" => Some(amount / env_f64("AI_BUDGET_ZAR_PER_USD", 20.0)),
        _ => None,
    }
}

/// The current month's AI budget and spend for a paid account; None for Free.
pub async fn current(state: &AppState, user_id: Uuid, is_basic: bool, is_pro: bool) -> Option<Budget> {
    if !is_basic && !is_pro {
        return None;
    }
    // The invoice covering today; an annual invoice is split into 12 budget
    // months counted from its start.
    let invoice: Option<(Option<f64>, f64, String, i32, DateTime<Utc>, DateTime<Utc>)> = sqlx::query_as(
        r#"
        WITH inv AS (
            SELECT net_usd::float8 AS net_usd, amount::float8 AS amount, currency,
                   GREATEST(1, ROUND(EXTRACT(EPOCH FROM (period_end - period_start)) / 2629800.0))::int AS months,
                   period_start, period_end
            FROM subscription_invoices
            WHERE user_id = $1 AND period_start <= NOW() AND period_end > NOW()
            ORDER BY period_start DESC
            LIMIT 1
        ), m AS (
            SELECT *, period_start + make_interval(months => LEAST(months - 1,
                       (date_part('year', age(NOW(), period_start)) * 12
                        + date_part('month', age(NOW(), period_start)))::int)) AS month_start
            FROM inv
        )
        SELECT net_usd, amount, currency, months, month_start,
               CASE WHEN months = 1 THEN period_end ELSE LEAST(period_end, month_start + INTERVAL '1 month') END
        FROM m
        "#,
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .unwrap_or_else(|e| {
        tracing::warn!("ai budget: invoice lookup failed: {e}");
        None
    });

    let fallback = if is_pro { FALLBACK_PRO_USD } else { FALLBACK_BASIC_USD };
    let (budget_usd, month_start, month_end) = match invoice {
        Some((net_usd, amount, currency, months, start, end)) => {
            let net = net_usd.or_else(|| to_usd(amount, &currency).map(|a| a * NET_ESTIMATE));
            let budget = net.map(|n| BUDGET_SHARE * n / months.max(1) as f64).filter(|b| *b > 0.0).unwrap_or(fallback);
            (budget, start, end)
        }
        None => {
            let now = Utc::now();
            let start: DateTime<Utc> = sqlx::query_scalar("SELECT date_trunc('month', NOW())")
                .fetch_one(&state.db)
                .await
                .unwrap_or(now);
            (fallback, start, start + chrono::Months::new(1))
        }
    };

    let spent_usd: f64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(cost_usd), 0)::float8 FROM llm_usage WHERE user_id = $1 AND created_at >= $2",
    )
    .bind(user_id)
    .bind(month_start)
    .fetch_one(&state.db)
    .await
    .unwrap_or(0.0);

    Some(Budget { budget_usd, spent_usd, month_start, month_end })
}

/// True the first time this budget month that the user is told their
/// allowance ran out; marks it so Kevin says it only once a month.
pub async fn first_exhausted_notice(state: &AppState, user_id: Uuid, budget: &Budget) -> bool {
    sqlx::query(
        "UPDATE users SET ai_budget_notified_for = $2
         WHERE id = $1 AND ai_budget_notified_for IS DISTINCT FROM $2",
    )
    .bind(user_id)
    .bind(budget.month_start)
    .execute(&state.db)
    .await
    .map(|r| r.rows_affected() == 1)
    .unwrap_or(false)
}

/// "12 January", for when the allowance renews.
pub fn renews_on(budget: &Budget) -> String {
    budget.month_end.format("%-d %B").to_string()
}

/// Where a user connects their own AI (Connect Kevin page), by role.
pub fn connect_link(role: &str) -> String {
    let base = match role {
        "INVESTOR" => "investor",
        "INTERMEDIARY" => "connector",
        _ => "startup",
    };
    crate::email::localize_links(&format!("kevin.metatron.id/{base}/kevin"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_by_share_used() {
        assert_eq!(level_for(0.0), Level::Full);
        assert_eq!(level_for(0.59), Level::Full);
        assert_eq!(level_for(0.60), Level::StepDown);
        assert_eq!(level_for(0.84), Level::StepDown);
        assert_eq!(level_for(0.85), Level::Cheap);
        assert_eq!(level_for(1.0), Level::Exhausted);
        assert_eq!(level_for(3.0), Level::Exhausted);
    }

    #[test]
    fn currencies() {
        assert_eq!(to_usd(10.0, "usd"), Some(10.0));
        assert_eq!(to_usd(8.46, "EUR"), Some(8.46));
        assert_eq!(to_usd(200.0, "ZAR"), Some(10.0));
        assert_eq!(to_usd(1.0, "GBP"), None);
    }
}
