//! Tidies the reasons Kevin's matching model writes. Founders and investors
//! read them, and the model keeps adding notes meant for nobody ("ticket size
//! is unstated") however firmly the prompt forbids it (2026-12-26).

/// Marks a note about data we don't have.
const MISSING: &[&str] = &[
    "unstated", "not stated", "unspecified", "not specified", "unknown", "undisclosed", "unclear", "not provided", "requires clarification",
];
/// Where such a note is tacked on to an otherwise good sentence.
const JOINS: &[&str] = &[", though ", ", although ", ", but ", ", and ", ", while "];

/// The reason without notes about missing data, and with `name` spelled right
/// (the model once wrote "FinFinTech Collective").
pub fn tidy(reason: &str, name: &str) -> String {
    let mut kept: Vec<String> = Vec::new();
    for sentence in reason.trim().split_inclusive(". ") {
        let lower = sentence.to_ascii_lowercase();
        let Some(at) = MISSING.iter().filter_map(|m| lower.find(m)).min() else {
            kept.push(sentence.trim().to_string());
            continue;
        };
        // Keep what came before the note, or drop the whole sentence.
        if let Some(cut) = JOINS.iter().filter_map(|j| lower[..at].rfind(j)).max() {
            kept.push(format!("{}.", &sentence[..cut].trim()));
        }
    }
    let text = kept.join(" ");
    if text.is_empty() {
        return "Kevin picked this out as a possible fit.".to_string();
    }
    unstutter(&text, name.trim())
}

fn unstutter(text: &str, name: &str) -> String {
    let first = name.split_whitespace().next().unwrap_or_default();
    for (end, _) in first.char_indices().skip(2) {
        let doubled = format!("{}{name}", &first[..end]);
        if text.contains(&doubled) {
            return text.replace(&doubled, name);
        }
    }
    text.to_string()
}

/// Tidies reasons saved before this existed. Messages people wrote themselves
/// (reach_out.rs) are left alone.
pub async fn tidy_saved(db: &sqlx::PgPool) -> Result<(), sqlx::Error> {
    let rows: Vec<(uuid::Uuid, Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
        r#"SELECT km.id, km.reasoning, km.intro_reasoning, km.display_name FROM kevin_matches km
            WHERE CONCAT_WS(' ', km.reasoning, km.intro_reasoning) ~* $1
              AND km.match_type <> 'own_contact' AND NOT EXISTS (SELECT 1 FROM contact_reach_outs r WHERE r.match_id = km.id)"#,
    )
    .bind(MISSING.join("|"))
    .fetch_all(db)
    .await?;
    for (id, reasoning, intro, name) in rows {
        let name = name.unwrap_or_default();
        sqlx::query("UPDATE kevin_matches SET reasoning = $2, intro_reasoning = $3 WHERE id = $1")
            .bind(id)
            .bind(reasoning.map(|r| tidy(&r, &name)))
            .bind(intro.map(|r| tidy(&r, &name)))
            .execute(db)
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::tidy;

    #[test]
    fn leaves_out_missing_data() {
        for (from, to) in [
            (
                "Collective backs seed-stage FinTech founders globally, though your $1M Angel round ticket size is unstated.",
                "Collective backs seed-stage FinTech founders globally.",
            ),
            (
                "AlbionVC matches your FinTech sector. However, their focus is strictly the UK. Their ticket size is unknown.",
                "AlbionVC matches your FinTech sector. However, their focus is strictly the UK.",
            ),
            ("They raise a $3.5M Seed. Your region is unstated, giving a neutral fit.", "They raise a $3.5M Seed."),
            ("Your investment thesis is not stated, making a fit unclear.", "Kevin picked this out as a possible fit."),
        ] {
            assert_eq!(tidy(from, "X"), to);
            assert_eq!(tidy(to, "X"), to);
        }
        // A real gap stays.
        let gap = "They invest globally, though their smallest cheque, $2M, is larger than your $1M round.";
        assert_eq!(tidy(gap, "X"), gap);
    }

    #[test]
    fn spells_the_name_right() {
        assert_eq!(tidy("FinFinTech Collective backs you.", "FinTech Collective"), "FinTech Collective backs you.");
        assert_eq!(tidy("TomTom backs Énergie.", "TomTom"), "TomTom backs Énergie.");
        assert_eq!(tidy("Éa é", ""), "Éa é");
    }
}
