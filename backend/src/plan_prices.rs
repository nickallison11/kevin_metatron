//! What the paid plans cost. One list for the whole system: the website
//! (`frontend/lib/pricing.ts`) and Kevin both read `frontend/lib/prices.json`.
//! Stripe charges its own prices, found by lookup key: change those as well.

use std::sync::OnceLock;

/// Plan, period, euro price, dollar price.
pub type PlanPrice = (&'static str, &'static str, String, String);

pub fn all() -> &'static [PlanPrice] {
    static PRICES: OnceLock<Vec<PlanPrice>> = OnceLock::new();
    PRICES.get_or_init(|| {
        let list: serde_json::Value =
            serde_json::from_str(include_str!("../../frontend/lib/prices.json")).unwrap_or_default();
        let amount = |plan: &str, period: &str, currency: &str| {
            list[plan][period][currency].as_f64().map(|n| format!("{n:.2}"))
        };
        [("Basic", "basic", "monthly"), ("Basic", "basic", "annual"), ("Pro", "pro", "monthly"), ("Pro", "pro", "annual")]
            .into_iter()
            .filter_map(|(name, plan, period)| Some((name, period, amount(plan, period, "EUR")?, amount(plan, period, "USD")?)))
            .collect()
    })
}

/// The prices for Kevin's prompt, one currency at a time: in one list, the
/// models mixed up euros and dollars.
pub fn in_words() -> String {
    let price = |plan: &str, period: &str, euro: bool| {
        all().iter().find(|p| p.0 == plan && p.1 == period).map(|p| if euro { format!("€{}", p.2) } else { format!("${}", p.3) }).unwrap_or_default()
    };
    ["Basic", "Pro"]
        .map(|plan| {
            format!(
                "{plan} in euros: {} a month, or {} a year. {plan} in dollars: {} a month, or {} a year (the euro and dollar numbers differ)",
                price(plan, "monthly", true), price(plan, "annual", true), price(plan, "monthly", false), price(plan, "annual", false)
            )
        })
        .join(". ")
}

/// The models mix up the euro and dollar plan prices ("Basic coûte 19,99 €")
/// and repeat an old mistake from the chat, whatever the prompt says. Only in
/// a reply that names the plan; every other amount stays as it is.
pub fn with_right_prices(text: &str) -> String {
    let names = |plan: &str| text.split(|c: char| !c.is_alphanumeric()).any(|w| w == plan);
    let mut s = text.to_string();
    for (_, _, euro, dollar) in all().iter().filter(|p| names(p.0)) {
        for (wrong, right, is_euro) in [(dollar, euro, true), (euro, dollar, false)] {
            for (w, r) in [(wrong.clone(), right.clone()), (wrong.replace('.', ","), right.replace('.', ","))] {
                let mut from = 0;
                while let Some(at) = s[from..].find(&w).map(|i| from + i) {
                    let end = at + w.len();
                    if price_in_euros(&s[..at], &s[end..]) == Some(is_euro) {
                        s.replace_range(at..end, &r);
                        from = at + r.len();
                    } else {
                        from = end;
                    }
                }
            }
        }
    }
    s
}

/// The currency written next to an amount: euros (true), dollars (false), or
/// None when there is none, or the amount is part of a longer number.
fn price_in_euros(before: &str, after: &str) -> Option<bool> {
    let digit = |c: char| c.is_ascii_digit();
    if before.ends_with(|c: char| digit(c) || c == '.' || c == ',') || after.starts_with(digit) {
        return None;
    }
    let ends = |t: &str| {
        if t.ends_with('€') || t.ends_with("EUR") { Some(true) } else if t.ends_with('$') || t.ends_with("USD") { Some(false) } else { None }
    };
    let next = after.trim_start_matches([' ', '\u{a0}', '\u{202f}']).to_lowercase();
    let starts = [("€", true), ("eur", true), ("$", false), ("us$", false), ("usd", false), ("us dollar", false), ("dollar", false)]
        .into_iter()
        // "€ 17.99 $19.99": that dollar sign belongs to the next amount.
        .find(|(x, _)| next.strip_prefix(x).is_some_and(|r| !r.trim_start().starts_with(digit)))
        .map(|(_, euro)| euro);
    ends(before).or(starts).or_else(|| ends(before.trim_end()))
}

#[cfg(test)]
mod tests {
    use super::{all, in_words, with_right_prices};

    #[test]
    fn the_shared_list_is_read_in_full() {
        assert_eq!(all().len(), 4);
        for (_, _, euro, dollar) in all() {
            assert!(in_words().contains(&format!("€{euro} ")) && in_words().contains(&format!("${dollar} ")));
        }
    }

    // Regression: "Basic coûte 19,99 €", copied from Kevin's own old mistake.
    #[test]
    fn swapped_plan_prices_are_put_right() {
        for (said, right) in [
            ("Basic coûte 19,99 € par mois.\n\n(Ou 19,99 $ par mois.)", "Basic coûte 17,99 € par mois.\n\n(Ou 19,99 $ par mois.)"),
            ("Basic kostet 199,99\u{a0}Euro im Jahr.", "Basic kostet 179,99\u{a0}Euro im Jahr."),
            ("Pro is €39.99 a month or EUR 399.99 a year.", "Pro is €35.99 a month or EUR 359.99 a year."),
            ("Pro costs $35.99 a month, or 359.99 dollars a year.", "Pro costs $39.99 a month, or 399.99 dollars a year."),
        ] {
            assert_eq!(with_right_prices(said), right);
        }
    }

    #[test]
    fn right_prices_and_other_amounts_stay() {
        for said in [
            "Basic is €17.99 or $19.99 a month. Pro is € 35.99 $39.99, or 359,99 € 399,99 $ a year.",
            "Your app at €19.99 a month is priced well.",
            "Basic aside, you raised €1,199.99 and 19.99 people said yes, or 19.995 €.",
        ] {
            assert_eq!(with_right_prices(said), said);
        }
    }
}
