//! Is a contact an investor or a founder? (2026-12-22)
//!
//! Founders keep only investors in My Network and investors keep only
//! founders; connectors keep both. Enrichment is asked which one a contact
//! is, without being told to trust the type it was listed under.

/// Added to every enrichment prompt; the answer lands in `type` and
/// `type_reason`.
pub const PROMPT: &str = r#"Also decide what this contact is TODAY, from evidence only. Do not trust the type they were listed under. Look for evidence of investing and of running a company separately, then answer.
"type" is one of:
- "investor": invests money in companies: an angel, a VC, family office or fund, or someone who invests at one. Whoever founded or runs an investment firm is an investor, not a founder.
- "founder": runs a startup or operating company they founded or lead today, or is that company itself. A company they sold, closed or left doesn't count, and neither does an investment firm or accelerator.
- "both": there is evidence for both today, such as someone running their startup who also makes angel investments.
- "neither": clearly something else, such as an employee, adviser, lawyer or journalist.
- "unclear": too little evidence, or you can't be sure this is the right person or company. Then leave the other fields null too.
"type_reason": the evidence in one short sentence, at most 15 words."#;

/// The only contact type an account may keep; None = both (connectors).
pub fn allowed(account_role: &str) -> Option<&'static str> {
    match account_role {
        "STARTUP" => Some("investor"),
        "INVESTOR" => Some("founder"),
        _ => None,
    }
}

/// The model's answer as one of the five values; anything else is dropped.
pub fn clean(answer: Option<&str>) -> Option<&'static str> {
    match answer?.trim().to_lowercase().as_str() {
        "investor" => Some("investor"),
        "founder" => Some("founder"),
        "both" => Some("both"),
        "neither" => Some("neither"),
        "unclear" => Some("unclear"),
        _ => None,
    }
}

/// What a metatron account says about its owner.
pub fn from_account(account_role: &str) -> Option<&'static str> {
    match account_role {
        "STARTUP" => Some("founder"),
        "INVESTOR" => Some("investor"),
        _ => None,
    }
}

/// Enrichment's answer together with the contact's own metatron account.
pub fn combine(found: Option<&'static str>, account: Option<&'static str>) -> Option<&'static str> {
    match (found, account) {
        (f, None) => f,
        (None | Some("neither") | Some("unclear"), a) => a,
        (Some(f), Some(a)) if f == a => Some(a),
        _ => Some("both"),
    }
}

/// May this contact be kept under `wanted`? Unchecked ones may; the page
/// marks them "Not checked".
pub fn fits(wanted: &str, check: Option<&str>, confirmed: bool) -> bool {
    confirmed || check.is_none_or(|c| c == wanted || c == "both")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_role_keeps_the_other_side() {
        assert_eq!(allowed("STARTUP"), Some("investor"));
        assert_eq!(allowed("INVESTOR"), Some("founder"));
        assert_eq!(allowed("INTERMEDIARY"), None);
    }

    #[test]
    fn model_answers_are_cleaned() {
        assert_eq!(clean(Some(" Investor ")), Some("investor"));
        assert_eq!(clean(Some("venture capitalist")), None);
        assert_eq!(clean(None), None);
    }

    #[test]
    fn account_settles_or_adds_to_the_answer() {
        assert_eq!(combine(Some("unclear"), Some("founder")), Some("founder"));
        assert_eq!(combine(None, Some("investor")), Some("investor"));
        assert_eq!(combine(Some("investor"), Some("founder")), Some("both"));
        assert_eq!(combine(Some("both"), Some("founder")), Some("both"));
        assert_eq!(combine(Some("founder"), Some("founder")), Some("founder"));
        assert_eq!(combine(Some("neither"), None), Some("neither"));
        assert_eq!(combine(None, None), None);
    }

    #[test]
    fn only_a_checked_mismatch_is_held_back() {
        assert!(fits("investor", Some("investor"), false));
        assert!(fits("investor", Some("both"), false));
        assert!(fits("investor", None, false));
        assert!(!fits("investor", Some("founder"), false));
        assert!(!fits("investor", Some("neither"), false));
        assert!(!fits("founder", Some("unclear"), false));
        assert!(fits("founder", Some("unclear"), true));
    }
}
