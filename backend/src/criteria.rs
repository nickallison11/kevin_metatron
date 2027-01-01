//! Which of an investor's own criteria a startup meets (2026-12-28): shown on
//! the match card, in emails and by Kevin instead of a "% fit".
//!
//! Worked out here, not by the model. Only criteria the investor gave count.
//! For sectors and places in other words ("Financial Services" for a fintech)
//! the model may point at the investor's own word; it is used only when that
//! word really is in what the investor gave.

use serde::{Deserialize, Serialize};

use crate::countries;
use crate::routes::kevin_matches::{ticket_fit, TicketFit};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Yes,
    No,
    /// The startup didn't say, or the two can't be compared.
    Unknown,
}

/// One criterion of a match, as each side reads it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Criterion {
    /// "sector", "stage", "region" or "cheque".
    pub key: String,
    pub state: State,
    /// What the investor looks for: "East Africa", "Cheques $50K–$250K".
    pub investor: String,
    /// What the startup is: "Kenya", "Raising $250K".
    pub startup: String,
}

#[derive(Default, Clone, Debug)]
pub struct Investor {
    pub sectors: Vec<String>,
    pub stages: Vec<String>,
    pub places: Vec<String>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    /// "€" when they gave their cheques in euros; dollars otherwise.
    pub sign: Option<&'static str>,
}

#[derive(Default, Clone, Debug)]
pub struct Startup {
    pub sectors: Vec<String>,
    pub stage: Option<String>,
    pub country: Option<String>,
    /// Their funding ask as they typed it.
    pub raise: Option<String>,
    /// Their own words, to confirm a market outside their home country.
    pub text: String,
}

/// The investor's own words the model pointed at, given full marks only.
#[derive(Default, Clone, Copy, Debug)]
pub struct Pointers<'a> {
    pub sector: Option<&'a str>,
    pub region: Option<&'a str>,
}

/// "Fintech, SaaS / Enterprise (B2B)" -> its parts. "Other" says nothing.
pub fn items(text: &str) -> Vec<String> {
    text.split([',', ';', '/', '(', ')', '|'])
        .map(|s| s.trim().trim_matches('.').trim().to_string())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("other"))
        .collect()
}

fn all_items(v: &[String]) -> Vec<String> {
    v.iter().flat_map(|s| items(s)).collect()
}

/// Lowercase letters and digits only: "Fin-Tech" and "fintech" are the same.
fn compact(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// "Fintech, SaaS +3".
pub fn few(v: &[String], max: usize) -> String {
    let shown = v.iter().take(max).map(|s| capital(s)).collect::<Vec<_>>().join(", ");
    if v.len() > max { format!("{shown} +{}", v.len() - max) } else { shown }
}

pub fn money(n: i64) -> String {
    if n >= 1_000_000 {
        let m = n as f64 / 1_000_000.0;
        if m.fract() == 0.0 { format!("${m:.0}M") } else { format!("${m:.1}M") }
    } else if n >= 1_000 {
        format!("${}K", n / 1_000)
    } else {
        format!("${n}")
    }
}

/// "$50K–$250K", "from $1M", "up to $500K".
pub fn cheque(min: Option<i64>, max: Option<i64>, sign: &str) -> Option<String> {
    let money = |n: i64| money(n).replacen('$', sign, 1);
    match (min.filter(|n| *n > 0), max.filter(|n| *n > 0)) {
        (Some(a), Some(b)) if a == b => Some(money(a)),
        (Some(a), Some(b)) => Some(format!("{}–{}", money(a), money(b))),
        (Some(a), None) => Some(format!("from {}", money(a))),
        (None, Some(b)) => Some(format!("up to {}", money(b))),
        (None, None) => None,
    }
}

/// "pre-seed" -> "Pre-seed", "series-a" -> "Series A".
pub fn stage_name(s: &str) -> String {
    let t = s.trim().to_lowercase();
    for (word, name) in [("pre-series", "Pre-Series"), ("series", "Series")] {
        if let Some(rest) = t.strip_prefix(word).and_then(|r| r.strip_prefix(['-', ' '])) {
            return format!("{name} {}", rest.to_uppercase());
        }
    }
    capital(&t)
}

// ---- Amounts ----

struct Amount {
    start: usize,
    end: usize,
    num: f64,
    unit: Option<f64>,
}

/// Every number in the text with its unit ("$1.5M", "500 thousand").
fn amounts(t: &str) -> Vec<Amount> {
    let b = t.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && (b[i].is_ascii_digit() || (matches!(b[i], b',' | b'.') && b.get(i + 1).is_some_and(u8::is_ascii_digit))) {
            i += 1;
        }
        let Ok(num) = t[start..i].replace(',', "").parse::<f64>() else { continue };
        let rest = &t[i..];
        let gap = rest.len() - rest.trim_start().len();
        let word: String = rest.trim_start().chars().take_while(char::is_ascii_alphabetic).collect();
        let unit = match word.as_str() {
            "k" | "thousand" => Some(1e3),
            "m" | "mm" | "mn" | "mil" | "mio" | "million" => Some(1e6),
            "b" | "bn" | "billion" => Some(1e9),
            _ => None,
        };
        if unit.is_some() {
            i += gap + word.len();
        }
        out.push(Amount { start, end: i, num, unit });
    }
    out
}

/// Money that isn't dollars, euros or pounds can't be compared with a cheque.
fn other_currency(lower: &str) -> bool {
    const WORDS: [&str; 21] = ["aud", "cad", "nzd", "sgd", "hkd", "inr", "lakh", "lakhs", "crore", "zar", "ngn", "kes", "ghs", "brl", "idr", "jpy", "cny", "rmb", "rand", "naira", "krw"];
    lower.contains(['₹', '₦', '₵', '¥', '₩'])
        || lower.split(|c: char| !c.is_ascii_alphabetic()).any(|w| WORDS.contains(&w))
        // "R20 million", "R$5m", "NZ$25,000"
        || lower.split(|c: char| c.is_whitespace() || matches!(c, '(' | ',' | '-' | '–')).any(|w| {
            ["nz$", "a$", "c$", "s$", "hk$"].iter().any(|p| w.starts_with(p)) || w.strip_prefix('r').is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit() || c == '$'))
        })
}

/// What the words right after an amount say it really is: not a cheque.
const NOT_CHEQUES: [&str; 9] = ["round size", "deal size", "revenue", "ebitda", "startup value", "fund size", "loan", "assets", "deployed"];

/// The smallest and largest cheque in a listed investor's own words:
/// "$250K-$5M (initial)", "$1-$4 million", "Up to $500k". None when it isn't
/// clear, so a fund's size is never read as a cheque.
pub fn cheques(text: &str) -> (Option<i64>, Option<i64>) {
    let t = text.to_lowercase();
    if other_currency(&t) {
        return (None, None);
    }
    let all = amounts(&t);
    let is_cheque = |end: usize| {
        let note: String = t[end..].chars().take(60).collect();
        let note = note.split([';', ',']).next().unwrap_or_default().to_string();
        !NOT_CHEQUES.iter().any(|w| note.contains(w))
    };
    for p in all.windows(2) {
        let (a, b) = (&p[0], &p[1]);
        let between: String = t[a.end..b.start].replace("usd", "").replace("us", "").replace("eur", "").replace("gbp", "").chars().filter(|c| !c.is_whitespace() && !"$€£+~".contains(*c)).collect();
        if !["-", "–", "—", "to"].contains(&between.as_str()) || !is_cheque(b.end) {
            continue;
        }
        let max = b.num * b.unit.or(a.unit).unwrap_or(1.0);
        let min = a.num * a.unit.or(if a.num * 1.0 < 1000.0 { b.unit } else { None }).unwrap_or(1.0);
        if min <= max && max >= 1000.0 {
            return ((min > 0.0).then_some(min as i64), Some(max as i64));
        }
    }
    // One amount only, and nothing that could be a fund or a total.
    let [one] = all.as_slice() else { return (None, None) };
    let v = one.num * one.unit.unwrap_or(1.0);
    if v < 1000.0 || !is_cheque(one.end) || t.contains("fund") || t.contains("total") {
        return (None, None);
    }
    let (v, before, after) = (Some(v as i64), &t[..one.start], &t[one.end..]);
    if before.contains("up to") || before.contains("max") {
        (None, v)
    } else if before.contains("min") || before.contains("from") || after.starts_with('+') {
        (v, None)
    } else {
        (v, v)
    }
}

/// A funding ask as (amount to compare, how to show it): "$1 Million via
/// SAFE" -> (1000000, "$1M"). Other currencies are shown but not compared.
pub fn raise(text: &str) -> Option<(Option<f64>, String)> {
    let t = text.to_lowercase();
    let a = amounts(&t).into_iter().find(|a| a.num * a.unit.unwrap_or(1.0) >= 1000.0)?;
    let v = a.num * a.unit.unwrap_or(1.0);
    if other_currency(&t) {
        // Lowercasing kept the byte positions only for plain text.
        let shown = text.get(..a.end).filter(|_| t.len() == text.len()).map(|s| s[s[..a.start].rfind(' ').map_or(0, |i| i + 1)..].to_string());
        return Some((None, shown.unwrap_or_else(|| text.trim().chars().take(30).collect())));
    }
    Some((Some(v), money(v as i64).replacen('$', sign(text), 1)))
}

/// The currency an amount is in, when it isn't dollars.
pub fn sign(text: &str) -> &'static str {
    let t = text.to_lowercase();
    let has = |sign: char, code: &str| t.contains(sign) || t.split(|c: char| !c.is_ascii_alphabetic()).any(|w| w == code);
    if t.contains('$') || has('$', "usd") {
        "$"
    } else if has('€', "eur") {
        "€"
    } else if has('£', "gbp") {
        "£"
    } else {
        "$"
    }
}

// ---- Stages ----

/// The stages a word covers, as steps from idea (0) to growth (8). Empty when
/// the word isn't a stage we know.
fn steps(word: &str) -> Vec<u8> {
    let w = word.to_lowercase().replace(['-', '_'], " ");
    let w = w.split_whitespace().collect::<Vec<_>>().join(" ");
    let starts = |p: &[&str]| p.iter().any(|p| w.starts_with(p));
    let series = |l: &str| l.chars().next().filter(|c| ('a'..='e').contains(c)).map(|c| 4 + (c as u8 - b'a').min(3));
    if let Some(rest) = w.strip_prefix("series ") {
        return match series(rest) {
            Some(n) if rest[1..].trim_start().starts_with('+') || rest.contains("onward") || rest.contains("and above") => (n..=8).collect(),
            Some(n) => vec![n],
            None => vec![],
        };
    }
    // "Series A, B, C"
    if w.len() == 1 {
        return series(&w).map(|n| vec![n]).unwrap_or_default();
    }
    if starts(&["all stage", "any stage", "stage agnostic", "agnostic", "multi stage"]) {
        (0..=8).collect()
    } else if starts(&["pre series a"]) {
        vec![3]
    } else if starts(&["pre seed", "preseed"]) {
        vec![1]
    } else if starts(&["seed", "late seed", "post seed", "early seed"]) {
        vec![2]
    } else if starts(&["idea", "prototype", "concept"]) {
        vec![0]
    } else if starts(&["angel"]) {
        vec![0, 1, 2]
    } else if starts(&["early growth"]) {
        vec![4, 5]
    } else if starts(&["early"]) {
        vec![1, 2, 3, 4]
    } else if starts(&["mid stage"]) {
        vec![5, 6]
    } else if starts(&["growth", "expansion", "scaling", "profitable"]) {
        vec![5, 6, 7, 8]
    } else if starts(&["late", "pre ipo", "private equity", "buyout"]) {
        vec![6, 7, 8]
    } else {
        vec![]
    }
}

/// The one step a startup is at.
fn step(stage: &str) -> Option<u8> {
    let w = stage.trim().to_lowercase();
    if w.starts_with("growth") || w.starts_with("profitable") {
        return Some(8);
    }
    items(&w).iter().find_map(|s| steps(s).first().copied())
}

fn stage_items(v: &[String]) -> Vec<String> {
    all_items(v)
        .iter()
        .flat_map(|s| s.split(" to ").flat_map(|s| s.split(" and ")).flat_map(|s| s.split(" & ")).map(|s| s.trim().to_string()).collect::<Vec<_>>())
        .filter(|s| !s.is_empty())
        .collect()
}

// ---- The four criteria ----

/// Sector words that mean any sector.
const ANY_SECTOR: [&str; 9] = ["agnostic", "sectoragnostic", "industryagnostic", "generalist", "allsectors", "anysector", "all", "any", "sectoragnosticfund"];

/// The item of `given` that holds the word the model pointed at.
fn pointed<'a>(given: &'a [String], word: Option<&str>) -> Option<&'a String> {
    let w = compact(word?);
    if w.len() < 2 {
        return None;
    }
    let near = |g: &str| (w.len() > 3 && g.contains(&w)) || (g.len() > 3 && w.contains(g));
    given.iter().find(|g| compact(g) == w).or_else(|| given.iter().find(|g| near(&compact(g))))
}

fn sector(i: &Investor, s: &Startup, pointer: Option<&str>) -> Option<Criterion> {
    let wants = all_items(&i.sectors);
    if wants.is_empty() {
        return None;
    }
    let has = all_items(&s.sectors);
    let c = |state, investor: String, startup: String| Some(Criterion { key: "sector".into(), state, investor, startup });
    let same = has.iter().find_map(|h| wants.iter().find(|w| compact(w) == compact(h)).map(|w| (w, h)));
    if let Some((w, h)) = same {
        return c(State::Yes, capital(w), capital(h));
    }
    let any = wants.iter().find(|w| ANY_SECTOR.contains(&compact(w).as_str()));
    if let Some(w) = pointed(&wants, pointer).or(any) {
        return c(State::Yes, capital(w), has.first().map(|h| capital(h)).unwrap_or_else(|| capital(w)));
    }
    if has.is_empty() {
        return c(State::Unknown, few(&wants, 2), "Sector not given".into());
    }
    c(State::No, few(&wants, 2), few(&has, 2))
}

fn stage(i: &Investor, s: &Startup) -> Option<Criterion> {
    let wants = stage_items(&i.stages);
    let known: Vec<(&String, Vec<u8>)> = wants.iter().map(|w| (w, steps(w))).filter(|(_, s)| !s.is_empty()).collect();
    if known.is_empty() {
        return None;
    }
    let names: Vec<String> = known.iter().map(|(w, _)| stage_name(w)).collect();
    let c = |state, investor: String, startup: String| Some(Criterion { key: "stage".into(), state, investor, startup });
    let Some(at) = s.stage.as_deref().and_then(step) else {
        return c(State::Unknown, few(&names, 2), "Stage not given".into());
    };
    let here = s.stage.as_deref().map(|t| stage_name(items(t).first().map(String::as_str).unwrap_or(t))).unwrap_or_default();
    let covers = |n: u8| known.iter().find(|(_, s)| s.contains(&n));
    if let Some((w, _)) = covers(at) {
        return c(State::Yes, stage_name(w), here);
    }
    // Pre-Series A lies between Seed and Series A.
    if at == 3 && covers(2).is_some() && covers(4).is_some() {
        return c(State::Yes, few(&names, 2), here);
    }
    c(State::No, few(&names, 2), here)
}

/// Words around a place that say nothing about where it is.
const AROUND: [&str; 24] = [
    "primarily", "mainly", "mostly", "largely", "including", "especially", "particularly", "specifically", "typically", "formerly", "focus", "focused",
    "focusing", "with", "a", "strong", "on", "in", "the", "based", "headquartered", "headquarters", "region", "regions",
];

/// "Europe (with a strong focus on the Nordic region)" -> Europe, Nordic.
pub fn places(given: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for item in all_items(given) {
        let parts = if countries::covers(&item, "US").is_some() {
            vec![item]
        } else {
            let t = item.replace("-focused", "").replace(" & ", " and ").replace('+', " and ");
            let words: Vec<&str> = t.split_whitespace().filter(|w| !AROUND.contains(&w.to_lowercase().as_str())).collect();
            words.split(|w| w.eq_ignore_ascii_case("and")).map(|p| p.join(" ")).collect()
        };
        for p in parts {
            if !p.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&p)) {
                out.push(p);
            }
        }
    }
    out
}

fn region(i: &Investor, s: &Startup, pointer: Option<&str>) -> Option<Criterion> {
    let wants = places(&i.places);
    if wants.is_empty() {
        return None;
    }
    let c = |state, investor: String, startup: String| Some(Criterion { key: "region".into(), state, investor, startup });
    let home = s.country.as_deref().and_then(|t| countries::resolve(t).or_else(|| items(t).iter().rev().find_map(|p| countries::place(p))));
    let shown = home.map(|(_, n)| n.to_string()).or_else(|| s.country.clone().filter(|t| !t.trim().is_empty()).map(|t| few(&items(&t), 1)));
    let name = |w: &str| countries::place(w).map(|(_, n)| n.to_string()).unwrap_or_else(|| capital(w));
    if let Some((code, _)) = home {
        if let Some(w) = wants.iter().find(|w| countries::covers(w, code) == Some(true)) {
            return c(State::Yes, name(w), shown.unwrap_or_default());
        }
    }
    if let Some(w) = pointed(&wants, pointer) {
        match home.and_then(|(code, _)| countries::covers(w, code)) {
            // A place we know that isn't where they are: only when it is the
            // market they name themselves (a US company selling in Africa).
            Some(_) if s.text.to_lowercase().contains(&w.to_lowercase()) => return c(State::Yes, name(w), name(w)),
            Some(_) => {}
            // A city or state ("New York").
            None => return c(State::Yes, name(w), shown.unwrap_or_else(|| name(w))),
        }
    }
    let names: Vec<String> = wants.iter().map(|w| name(w)).collect();
    let Some(shown) = shown else { return c(State::Unknown, few(&names, 2), "Country not given".into()) };
    let understood = home.is_some_and(|(code, _)| wants.iter().any(|w| countries::covers(w, code).is_some()));
    c(if understood { State::No } else { State::Unknown }, few(&names, 2), shown)
}

fn size(i: &Investor, s: &Startup) -> Option<Criterion> {
    let investor = cheque(i.min, i.max, i.sign.unwrap_or("$")).map(|t| format!("Cheques {t}"))?;
    let asked = s.raise.as_deref().and_then(raise);
    let state = match ticket_fit(asked.as_ref().and_then(|r| r.0), i.min, i.max) {
        TicketFit::Fits => State::Yes,
        TicketFit::TooBig | TicketFit::TooSmall => State::No,
        TicketFit::Unknown => State::Unknown,
    };
    let startup = asked.map_or_else(|| "Raise not given".to_string(), |(_, t)| format!("Raising {t}"));
    Some(Criterion { key: "cheque".into(), state, investor, startup })
}

pub fn check(i: &Investor, s: &Startup, p: Pointers) -> Vec<Criterion> {
    [sector(i, s, p.sector), stage(i, s), region(i, s, p.region), size(i, s)].into_iter().flatten().collect()
}

/// Works the criteria out again after a change, without the model: a word it
/// pointed at before still counts while the startup's side of it is the same.
pub fn recheck(i: &Investor, s: &Startup, saved: &[Criterion]) -> Vec<Criterion> {
    let was = |key: &str| saved.iter().find(|c| c.key == key && c.state == State::Yes);
    let sector = was("sector").filter(|c| all_items(&s.sectors).iter().any(|x| compact(x) == compact(&c.startup)));
    let now = region(i, s, None);
    let place = was("region").filter(|c| c.startup == c.investor || now.as_ref().is_some_and(|n| n.startup == c.startup));
    check(i, s, Pointers { sector: sector.map(|c| c.investor.as_str()), region: place.map(|c| c.investor.as_str()) })
}

// ---- What is still missing ----

/// One of the four criteria someone hasn't filled in yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    Sector,
    Stage,
    Region,
    /// The investor's cheque size, or what the founder is raising.
    Money,
}

pub fn investor_gaps(i: &Investor) -> Vec<Gap> {
    let mut out = vec![];
    if all_items(&i.sectors).is_empty() {
        out.push(Gap::Sector);
    }
    if !stage_items(&i.stages).iter().any(|s| !steps(s).is_empty()) {
        out.push(Gap::Stage);
    }
    if places(&i.places).is_empty() {
        out.push(Gap::Region);
    }
    if cheque(i.min, i.max, "$").is_none() {
        out.push(Gap::Money);
    }
    out
}

pub fn startup_gaps(s: &Startup) -> Vec<Gap> {
    let mut out = vec![];
    if all_items(&s.sectors).is_empty() {
        out.push(Gap::Sector);
    }
    if s.stage.as_deref().and_then(step).is_none() {
        out.push(Gap::Stage);
    }
    if s.country.as_deref().is_none_or(|c| c.trim().is_empty()) {
        out.push(Gap::Region);
    }
    if s.raise.as_deref().and_then(raise).is_none() {
        out.push(Gap::Money);
    }
    out
}

/// What the startup didn't say, so a count below the total isn't read as a no:
/// "Raise not given", or to the founder "Add your raise to compare it".
pub fn missing_note(list: &[Criterion], investor_reads: bool) -> Option<String> {
    let missing: Vec<&Criterion> = list.iter().filter(|c| c.state == State::Unknown && c.startup.ends_with("not given")).collect();
    if missing.is_empty() {
        return None;
    }
    if investor_reads {
        return Some(missing.iter().map(|c| c.startup.as_str()).collect::<Vec<_>>().join(" · "));
    }
    let words: Vec<&str> = missing
        .iter()
        .map(|c| match c.key.as_str() {
            "cheque" => "raise",
            "region" => "country",
            k => k,
        })
        .collect();
    let it = if words.len() == 1 { "it" } else { "them" };
    Some(format!("Add your {} to compare {it}", words.join(" and ")))
}

// ---- How it reads ----

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Item {
    pub key: String,
    pub state: State,
    pub text: String,
}

/// The criteria as one side sees them.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct View {
    pub met: usize,
    pub total: usize,
    /// "Meets 3 of your 4 criteria" / "You meet 3 of their 4 criteria".
    pub text: String,
    /// "3 of 4", where there is no room for more.
    pub short: String,
    pub items: Vec<Item>,
}

/// None when the investor gave no criteria, or the match is older than them.
pub fn view(list: Option<&[Criterion]>, investor_reads: bool) -> Option<View> {
    let list = list.filter(|l| !l.is_empty())?;
    let total = list.len();
    let met = list.iter().filter(|c| c.state == State::Yes).count();
    let text = match (investor_reads, total) {
        (true, 1) if met == 1 => "Meets your one criterion".to_string(),
        (true, 1) => "Doesn't meet your one criterion".to_string(),
        (false, 1) if met == 1 => "You meet their one criterion".to_string(),
        (false, 1) => "You don't meet their one criterion".to_string(),
        (true, _) => format!("Meets {met} of your {total} criteria"),
        (false, _) => format!("You meet {met} of their {total} criteria"),
    };
    let items = list
        .iter()
        .map(|c| Item { key: c.key.clone(), state: c.state, text: if investor_reads { c.startup.clone() } else { c.investor.clone() } })
        .collect();
    Some(View { met, total, text, short: format!("{met} of {total}"), items })
}

impl View {
    /// For Kevin, who tells people in his own words.
    pub fn for_kevin(&self) -> String {
        let of = |s: State| self.items.iter().filter(|i| i.state == s).map(|i| i.text.as_str()).collect::<Vec<_>>().join(", ");
        let mut t = self.text.clone();
        for (label, list) in [("met", of(State::Yes)), ("not met", of(State::No)), ("can't tell", of(State::Unknown))] {
            if !list.is_empty() {
                t.push_str(&format!("; {label}: {list}"));
            }
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Vec<String> {
        vec![s.to_string()]
    }
    fn kasuku() -> Startup {
        Startup {
            sectors: v("FinTech, Payments"),
            stage: Some("seed".into()),
            country: Some("KE".into()),
            raise: Some("$250K via SAFE".into()),
            text: String::new(),
        }
    }
    fn states(i: &Investor, s: &Startup, p: Pointers) -> Vec<(String, State)> {
        check(i, s, p).into_iter().map(|c| (c.key, c.state)).collect()
    }

    #[test]
    fn all_four_both_ways() {
        let i = Investor { sectors: v("Fintech"), stages: vec!["pre-seed".into(), "seed".into()], places: v("East Africa"), min: Some(50_000), max: Some(250_000), sign: None };
        let c = check(&i, &kasuku(), Pointers::default());
        let a = view(Some(&c), true).unwrap();
        assert_eq!(a.text, "Meets 4 of your 4 criteria");
        assert_eq!(a.items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(), ["FinTech", "Seed", "Kenya", "Raising $250K"]);
        let b = view(Some(&c), false).unwrap();
        assert_eq!(b.text, "You meet 4 of their 4 criteria");
        assert_eq!(b.items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(), ["Fintech", "Seed", "East Africa", "Cheques $50K–$250K"]);
    }

    #[test]
    fn only_given_criteria_count() {
        assert!(view(Some(&check(&Investor::default(), &kasuku(), Pointers::default())), true).is_none());
        let i = Investor { stages: v("seed"), sectors: v("Other"), ..Default::default() };
        assert_eq!(view(Some(&check(&i, &kasuku(), Pointers::default())), false).unwrap().text, "You meet their one criterion");
        assert!(view(None, true).is_none());
    }

    #[test]
    fn missing_startup_data_is_unknown_not_a_no() {
        let i = Investor { sectors: v("Fintech"), stages: v("Seed"), places: v("Kenya"), min: Some(1), max: Some(100_000), sign: None };
        let c = check(&i, &Startup::default(), Pointers::default());
        assert!(c.iter().all(|c| c.state == State::Unknown), "{c:?}");
        assert_eq!(c[3].startup, "Raise not given");
    }

    #[test]
    fn what_is_missing() {
        let i = Investor { sectors: v("Fintech"), stages: v("Seed"), places: v("Kenya"), min: Some(1), max: Some(100_000), sign: None };
        assert!(investor_gaps(&i).is_empty() && startup_gaps(&kasuku()).is_empty());
        assert_eq!(investor_gaps(&Investor::default()), [Gap::Sector, Gap::Stage, Gap::Region, Gap::Money]);
        assert_eq!(startup_gaps(&Startup::default()), [Gap::Sector, Gap::Stage, Gap::Region, Gap::Money]);
        // "Other" and "to be decided" say nothing; rand can't be compared but is an answer.
        assert_eq!(investor_gaps(&Investor { sectors: v("Other"), ..i.clone() }), [Gap::Sector]);
        assert_eq!(startup_gaps(&Startup { raise: Some("structure TBD".into()), ..kasuku() }), [Gap::Money]);
        assert!(startup_gaps(&Startup { raise: Some("R5 million".into()), ..kasuku() }).is_empty());

        let c = check(&i, &Startup { raise: None, ..kasuku() }, Pointers::default());
        assert_eq!(missing_note(&c, true).as_deref(), Some("Raise not given"));
        assert_eq!(missing_note(&c, false).as_deref(), Some("Add your raise to compare it"));
        assert_eq!(missing_note(&check(&i, &kasuku(), Pointers::default()), true), None);
    }

    #[test]
    fn a_change_is_counted_without_the_model() {
        let mut i = Investor { sectors: v("Financial Services"), stages: v("Seed"), min: Some(50_000), max: Some(250_000), ..Default::default() };
        let saved = check(&i, &kasuku(), Pointers { sector: Some("Financial Services"), region: None });
        assert_eq!(view(Some(&saved), false).unwrap().short, "3 of 3");
        // The investor adds a region: the fourth criterion appears, the model's word stays.
        i.places = v("Africa");
        assert_eq!(view(Some(&recheck(&i, &kasuku(), &saved)), false).unwrap().short, "4 of 4");
        // The startup moves to another sector: the old word no longer counts.
        let moved = Startup { sectors: v("Farming"), ..kasuku() };
        assert_eq!(view(Some(&recheck(&i, &moved, &saved)), false).unwrap().short, "3 of 4");
        // The investor drops that sector.
        i.sectors = v("Gaming");
        assert_eq!(view(Some(&recheck(&i, &kasuku(), &saved)), false).unwrap().short, "3 of 4");
    }

    #[test]
    fn the_model_can_only_point_at_real_words() {
        let i = Investor { sectors: v("Financial Services, Healthcare"), ..Default::default() };
        let point = |w| Pointers { sector: Some(w), region: None };
        assert_eq!(states(&i, &kasuku(), point("Financial Services")), [("sector".to_string(), State::Yes)]);
        assert_eq!(states(&i, &kasuku(), point("Payments")), [("sector".to_string(), State::No)]);
        assert_eq!(states(&i, &kasuku(), point("")), [("sector".to_string(), State::No)]);
        assert_eq!(states(&Investor { sectors: v("Sector Agnostic"), ..i }, &kasuku(), Pointers::default()), [("sector".to_string(), State::Yes)]);
    }

    #[test]
    fn stages() {
        let yes = |wants: &str, at: &str| stage(&Investor { stages: v(wants), ..Default::default() }, &Startup { stage: Some(at.into()), ..Default::default() }).map(|c| c.state);
        for (wants, at) in [
            ("Pre-Seed, Seed, Series A", "seed"),
            ("Early Stage Venture", "pre-seed"),
            ("Series B+", "series-c"),
            ("Early to Growth Stage", "series-b"),
            ("Seed, Series A", "pre-series-a"),
            ("Series A, B, C", "series-c"),
            ("All stages", "idea"),
            ("Growth Equity", "growth"),
            ("Growth Stage (Series B, C)", "Series B"),
        ] {
            assert_eq!(yes(wants, at), Some(State::Yes), "{wants} / {at}");
        }
        for (wants, at) in [("Series A, Series B", "seed"), ("Pre-Seed", "seed"), ("Late Stage", "series-a"), ("Seed", "pre-series-a")] {
            assert_eq!(yes(wants, at), Some(State::No), "{wants} / {at}");
        }
        assert_eq!(yes("Venture Debt", "seed"), None);
    }

    #[test]
    fn places() {
        let at = |wants: &str, country: &str, text: &str, p: Option<&str>| {
            let s = Startup { country: Some(country.into()), text: text.into(), ..Default::default() };
            region(&Investor { places: v(wants), ..Default::default() }, &s, p).unwrap()
        };
        for (wants, country) in [
            ("United States (primarily), Global", "ZA"),
            ("USA, Canada", "US"),
            ("Sub-Saharan Africa", "ZA"),
            ("New York, United States", "US"),
            ("MENA", "EG"),
            ("UK", "GB"),
            ("EMEA", "KE"),
            ("Nordics", "SE"),
            ("Southeast Asia", "ID"),
            ("Africa", "South Africa"),
            ("North America", "San Francisco, United States"),
        ] {
            assert_eq!(at(wants, country, "", None).state, State::Yes, "{wants} / {country}");
        }
        for (wants, country) in [("United States", "ZA"), ("Sub-Saharan Africa", "EG"), ("Europe, Israel", "US"), ("California, CA, United States", "CA")] {
            assert_eq!(at(wants, country, "", None).state, State::No, "{wants} / {country}");
        }
        for (wants, clean) in [
            ("Europe (with a strong focus on Nordic region), United States", "Europe|Nordic|United States"),
            ("United States (primarily New York City and San Francisco, California)", "United States|New York City|San Francisco|California"),
            ("US-focused, Bosnia and Herzegovina, US & Canada", "US|Bosnia and Herzegovina|Canada"),
        ] {
            assert_eq!(super::places(&v(wants)).join("|"), clean);
        }
        // Only a city: we can't tell, unless the model points at it.
        assert_eq!(at("New York", "US", "", None).state, State::Unknown);
        assert_eq!(at("New York", "US", "", Some("New York")).state, State::Yes);
        // A US company selling in Africa, but only when it says so itself.
        let c = at("Africa", "US", "Payments for African traders", Some("Africa"));
        assert_eq!((c.state, c.startup.as_str()), (State::Yes, "Africa"));
        assert_eq!(at("Africa", "US", "Payments", Some("Africa")).state, State::No);
    }

    #[test]
    fn listed_cheques() {
        let k = |a: i64, b: i64| (Some(a * 1000), Some(b * 1000));
        for (t, want) in [
            ("$1M-$10M", k(1000, 10_000)),
            ("$100K - $5.0M", k(100, 5000)),
            ("$1-$4 million (follow-on investments)", k(1000, 4000)),
            ("$500,000 - $5 million (initial cheque), $823,000 (angel rounds)", k(500, 5000)),
            ("US$10,000,000 - US$50,000,000", k(10_000, 50_000)),
            ("$300,000 to $4 million (Venture Capital), $2M to $10M in EBITDA", k(300, 4000)),
            ("Up to £300k (typically £100k-£300k)", k(100, 300)),
            ("Up to $10 million", (None, Some(10_000_000))),
            ("$50K+", (Some(50_000), None)),
            ("$500k", k(500, 500)),
            ("0-€100k", (None, Some(100_000))),
            ("$3M-$10M (Average Round Size)", (None, None)),
            ("USD 2M - USD 8M (core investments); USD 500k - several millions", k(2000, 8000)),
            ("$500K - $2MM", k(500, 2000)),
            ("NZ$25,000 - NZ$10M", (None, None)),
            ("$25 million fund (Vayner/RSE)", (None, None)),
            ("~$26 million (initial fund), over $1 billion in assets under management", (None, None)),
            ("INR 25 lakhs - INR 2 crore, ($250K - $1M)", (None, None)),
            ("$5B+ deployed since inception, with individual investments varying.", (None, None)),
            ("Varies accordingly, aligning with the needs of the portfolio companies", (None, None)),
        ] {
            assert_eq!(cheques(t), want, "{t}");
        }
    }

    #[test]
    fn raises() {
        for (t, want) in [
            ("$1 Million investment via an Angel Round (SAFE).", Some((Some(1e6), "$1M"))),
            ("€500k", Some((Some(5e5), "€500K"))),
            ("1500000 USD", Some((Some(1.5e6), "$1.5M"))),
            ("R20 million", Some((None, "R20 million"))),
            ("Seed round of 2", None),
        ] {
            assert_eq!(raise(t), want.map(|(a, s)| (a, s.to_string())), "{t}");
        }
    }

    #[test]
    fn names() {
        assert_eq!(stage_name("pre-seed"), "Pre-seed");
        assert_eq!(stage_name("series-a"), "Series A");
        assert_eq!(stage_name("pre-series-a"), "Pre-Series A");
        assert_eq!(cheque(Some(10_000_000), Some(50_000_000), sign("€10M-€50M")).unwrap(), "€10M–€50M");
        assert_eq!((sign("$1M (EUR fund)"), sign("up to £1M"), sign("500k USD")), ("$", "£", "$"));
        assert_eq!(few(&["fintech".into(), "SaaS".into(), "AI".into()], 2), "Fintech, SaaS +1");
    }
}
