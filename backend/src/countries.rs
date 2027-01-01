//! Country names by ISO code (the same list as frontend/lib/countries.ts),
//! and the region words a programme's location might use for them.

const COUNTRIES: &[(&str, &str)] = &[
    ("AF", "Afghanistan"),
    ("AL", "Albania"),
    ("DZ", "Algeria"),
    ("AD", "Andorra"),
    ("AO", "Angola"),
    ("AG", "Antigua and Barbuda"),
    ("AR", "Argentina"),
    ("AM", "Armenia"),
    ("AU", "Australia"),
    ("AT", "Austria"),
    ("AZ", "Azerbaijan"),
    ("BS", "Bahamas"),
    ("BH", "Bahrain"),
    ("BD", "Bangladesh"),
    ("BB", "Barbados"),
    ("BE", "Belgium"),
    ("BZ", "Belize"),
    ("BJ", "Benin"),
    ("BT", "Bhutan"),
    ("BO", "Bolivia"),
    ("BA", "Bosnia and Herzegovina"),
    ("BW", "Botswana"),
    ("BR", "Brazil"),
    ("BN", "Brunei"),
    ("BG", "Bulgaria"),
    ("BF", "Burkina Faso"),
    ("BI", "Burundi"),
    ("CV", "Cabo Verde"),
    ("KH", "Cambodia"),
    ("CM", "Cameroon"),
    ("CA", "Canada"),
    ("TD", "Chad"),
    ("CL", "Chile"),
    ("CN", "China"),
    ("CO", "Colombia"),
    ("KM", "Comoros"),
    ("CG", "Congo"),
    ("CR", "Costa Rica"),
    ("HR", "Croatia"),
    ("CY", "Cyprus"),
    ("CZ", "Czech Republic"),
    ("DK", "Denmark"),
    ("DJ", "Djibouti"),
    ("DM", "Dominica"),
    ("DO", "Dominican Republic"),
    ("EC", "Ecuador"),
    ("EG", "Egypt"),
    ("SV", "El Salvador"),
    ("GQ", "Equatorial Guinea"),
    ("EE", "Estonia"),
    ("SZ", "Eswatini"),
    ("ET", "Ethiopia"),
    ("FJ", "Fiji"),
    ("FI", "Finland"),
    ("FR", "France"),
    ("GA", "Gabon"),
    ("GM", "Gambia"),
    ("GE", "Georgia"),
    ("DE", "Germany"),
    ("GH", "Ghana"),
    ("GR", "Greece"),
    ("GD", "Grenada"),
    ("GT", "Guatemala"),
    ("GN", "Guinea"),
    ("GW", "Guinea-Bissau"),
    ("GY", "Guyana"),
    ("HN", "Honduras"),
    ("HU", "Hungary"),
    ("IS", "Iceland"),
    ("IN", "India"),
    ("ID", "Indonesia"),
    ("IQ", "Iraq"),
    ("IE", "Ireland"),
    ("IL", "Israel"),
    ("IT", "Italy"),
    ("JM", "Jamaica"),
    ("JP", "Japan"),
    ("JO", "Jordan"),
    ("KZ", "Kazakhstan"),
    ("KE", "Kenya"),
    ("KI", "Kiribati"),
    ("KW", "Kuwait"),
    ("KG", "Kyrgyzstan"),
    ("LA", "Laos"),
    ("LV", "Latvia"),
    ("LB", "Lebanon"),
    ("LS", "Lesotho"),
    ("LR", "Liberia"),
    ("LI", "Liechtenstein"),
    ("LT", "Lithuania"),
    ("LU", "Luxembourg"),
    ("MG", "Madagascar"),
    ("MW", "Malawi"),
    ("MY", "Malaysia"),
    ("MV", "Maldives"),
    ("MT", "Malta"),
    ("MH", "Marshall Islands"),
    ("MR", "Mauritania"),
    ("MU", "Mauritius"),
    ("MX", "Mexico"),
    ("FM", "Micronesia"),
    ("MD", "Moldova"),
    ("MC", "Monaco"),
    ("MN", "Mongolia"),
    ("ME", "Montenegro"),
    ("MA", "Morocco"),
    ("MZ", "Mozambique"),
    ("NA", "Namibia"),
    ("NR", "Nauru"),
    ("NP", "Nepal"),
    ("NL", "Netherlands"),
    ("NZ", "New Zealand"),
    ("NE", "Niger"),
    ("NG", "Nigeria"),
    ("MK", "North Macedonia"),
    ("NO", "Norway"),
    ("OM", "Oman"),
    ("PK", "Pakistan"),
    ("PW", "Palau"),
    ("PA", "Panama"),
    ("PG", "Papua New Guinea"),
    ("PY", "Paraguay"),
    ("PE", "Peru"),
    ("PH", "Philippines"),
    ("PL", "Poland"),
    ("PT", "Portugal"),
    ("QA", "Qatar"),
    ("RO", "Romania"),
    ("RW", "Rwanda"),
    ("KN", "Saint Kitts and Nevis"),
    ("LC", "Saint Lucia"),
    ("VC", "Saint Vincent and the Grenadines"),
    ("WS", "Samoa"),
    ("SM", "San Marino"),
    ("ST", "Sao Tome and Principe"),
    ("SA", "Saudi Arabia"),
    ("SN", "Senegal"),
    ("RS", "Serbia"),
    ("SC", "Seychelles"),
    ("SL", "Sierra Leone"),
    ("SG", "Singapore"),
    ("SK", "Slovakia"),
    ("SI", "Slovenia"),
    ("SB", "Solomon Islands"),
    ("ZA", "South Africa"),
    ("ES", "Spain"),
    ("LK", "Sri Lanka"),
    ("SR", "Suriname"),
    ("SE", "Sweden"),
    ("CH", "Switzerland"),
    ("TW", "Taiwan"),
    ("TJ", "Tajikistan"),
    ("TZ", "Tanzania"),
    ("TH", "Thailand"),
    ("TL", "Timor-Leste"),
    ("TG", "Togo"),
    ("TO", "Tonga"),
    ("TT", "Trinidad and Tobago"),
    ("TN", "Tunisia"),
    ("TR", "Turkey"),
    ("TM", "Turkmenistan"),
    ("TV", "Tuvalu"),
    ("UG", "Uganda"),
    ("UA", "Ukraine"),
    ("AE", "United Arab Emirates"),
    ("GB", "United Kingdom"),
    ("US", "United States"),
    ("UY", "Uruguay"),
    ("UZ", "Uzbekistan"),
    ("VU", "Vanuatu"),
    ("VN", "Vietnam"),
    ("ZM", "Zambia"),
];

const REGIONS: &[(&str, &str)] = &[
    (
        "(africa|african)",
        "DZ AO BJ BW BF BI CV CM CF TD KM CG CD CI DJ EG GQ ER SZ ET GA GM GH GN GW KE LS LR LY MG MW ML MR MU MA MZ NA NE NG RW ST SN SC SL SO ZA SS SD TZ TG TN UG ZM ZW",
    ),
    ("(middle east|mena|gcc|gulf)", "AE BH IL IQ IR JO KW LB OM PS QA SA SY TR YE EG MA TN DZ LY"),
    (
        "(europe|european|emea)",
        "AL AD AT BY BE BA BG HR CY CZ DK EE FI FR DE GR HU IS IE IT XK LV LI LT LU MT MD MC ME NL MK NO PL PT RO RU SM RS SK SI ES SE CH UA GB VA",
    ),
    ("(asia|apac)", "AF AM AZ BD BT BN KH CN GE IN ID JP KZ KG LA MY MV MN MM NP KP KR PK PH SG LK TW TJ TH TL TM UZ VN HK"),
    ("(north america)", "US CA"),
    (
        "(latin america|latam|south america|caribbean)",
        "MX AG AR BS BB BZ BO BR CL CO CR CU DM DO EC SV GD GT GY HT HN JM NI PA PY PE KN LC VC SR TT UY VE",
    ),
    ("(oceania|australasia|pacific)", "AU FJ KI MH FM NR NZ PW PG WS SB TO TV VU"),
];

/// The country's name and code, from either one ("ZA" or "South Africa").
pub fn resolve(country: &str) -> Option<(&'static str, &'static str)> {
    let c = country.trim();
    COUNTRIES
        .iter()
        .find(|(code, name)| code.eq_ignore_ascii_case(c) || name.eq_ignore_ascii_case(c))
        .map(|(code, name)| (*code, *name))
}

/// Country codes from codes or names, repeats and unknown ones dropped; at most 20.
pub fn clean_codes(places: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for p in places {
        if let Some((code, _)) = resolve(p).or_else(|| place(p)) {
            if !out.iter().any(|o| o == code) {
                out.push(code.to_string());
            }
        }
    }
    out.truncate(20);
    out
}

/// "Kenya, United Kingdom" from codes; None when there are none.
pub fn names(codes: &[String]) -> Option<String> {
    let all: Vec<&str> = codes.iter().map(|c| resolve(c).map_or(c.as_str(), |(_, n)| n)).collect();
    (!all.is_empty()).then(|| all.join(", "))
}

/// Other names people use for a country, and city or state codes that would
/// otherwise read as one ("CA" is mostly California).
const ALSO: &[(&str, &str)] = &[
    ("us", "US"), ("usa", "US"), ("u s", "US"), ("u s a", "US"), ("united states of america", "US"), ("america", "US"),
    ("uk", "GB"), ("great britain", "GB"), ("britain", "GB"), ("england", "GB"), ("scotland", "GB"), ("uae", "AE"),
    ("czechia", "CZ"), ("the netherlands", "NL"), ("holland", "NL"), ("turkiye", "TR"),
];

/// Places investors name that aren't in the list above.
const MORE: &[(&str, &str)] = &[
    ("KR", "South Korea"), ("KR", "Korea"), ("HK", "Hong Kong"), ("RU", "Russia"), ("CI", "Ivory Coast"), ("CI", "Côte d'Ivoire"),
    ("CD", "DR Congo"), ("IR", "Iran"), ("PS", "Palestine"), ("XK", "Kosovo"),
];

const ANYWHERE: &[&str] = &["global", "globally", "worldwide", "international", "internationally", "anywhere", "global focus", "all regions"];

/// Parts of a continent, and groups that cross them.
const PARTS: &[(&str, &str)] = &[
    ("east africa|eastern africa", "BI DJ ER ET KE RW SO SS TZ UG"),
    ("west africa|western africa", "BF BJ CI CV GH GM GN GW LR ML MR NE NG SL SN TG"),
    ("southern africa", "AO BW LS MG MU MW MZ NA SZ ZA ZM ZW"),
    ("north africa|northern africa|maghreb", "DZ EG LY MA TN"),
    ("southeast asia|south east asia|sea|asean", "BN ID KH LA MM MY PH SG TH TL VN"),
    ("south asia", "AF BD BT IN LK MV NP PK"),
    ("east asia", "CN HK JP KR MN TW"),
    ("nordics|nordic|scandinavia|nordic countries", "DK FI IS NO SE"),
    ("baltics|baltic|baltic states", "EE LT LV"),
    ("dach|dach region", "AT CH DE"),
    ("benelux", "BE LU NL"),
    ("western europe", "AT BE CH DE FR GB IE LI LU MC NL"),
    ("southern europe", "AD CY ES GR IT MT PT SM VA"),
    ("eastern europe|central eastern europe|central and eastern europe|central europe|cee", "AL BA BG BY CZ EE HR HU LT LV MD ME MK PL RO RS SI SK UA XK"),
    ("european union|eu", "AT BE BG CY CZ DE DK EE ES FI FR GR HR HU IE IT LT LU LV MT NL PL PT RO SE SI SK"),
];

fn plain(s: &str) -> String {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// A country from how people write it in a list: "USA", "Kenya". Two letters
/// only when they can't be a US state.
pub fn place(text: &str) -> Option<(&'static str, &'static str)> {
    let t = plain(text);
    if let Some((_, code)) = ALSO.iter().find(|(w, _)| *w == t) {
        return resolve(code);
    }
    if t.len() <= 2 {
        return None;
    }
    resolve(text).or_else(|| MORE.iter().find(|(_, n)| plain(n) == t).copied())
}

/// Whether a place someone invests in covers a country. None when we don't
/// know the place ("New York", "Emerging markets").
pub fn covers(text: &str, code: &str) -> Option<bool> {
    let t = plain(text);
    if ANYWHERE.contains(&t.as_str()) {
        return Some(true);
    }
    if let Some((c, _)) = place(text) {
        return Some(c == code);
    }
    let has = |codes: &str| codes.split(' ').any(|c| c == code);
    let wide = |name: &str| REGIONS.iter().find(|(w, _)| w.trim_matches(['(', ')']).split('|').any(|w| w == name)).map(|(_, c)| *c).unwrap_or("");
    let any = |names: &[&str]| Some(names.iter().any(|n| has(wide(n))));
    match t.as_str() {
        "emea" => return any(&["europe", "middle east", "africa"]),
        "asia pacific" | "apac" => return any(&["asia", "oceania"]),
        "americas" | "the americas" => return any(&["north america", "latin america"]),
        "pan africa" | "pan african" => return any(&["africa"]),
        "sub saharan africa" => return Some(has(wide("africa")) && !["DZ", "EG", "LY", "MA", "TN"].contains(&code)),
        _ => {}
    }
    if let Some((_, codes)) = PARTS.iter().find(|(w, _)| w.split('|').any(|w| w == t)) {
        return Some(has(codes));
    }
    let codes = wide(&t);
    (!codes.is_empty()).then(|| has(codes))
}

/// The countries a written place stands for: one for "Kenya", many for "East
/// Africa", None when it isn't a place. "Global" isn't one here.
pub fn codes_of(text: &str) -> Option<Vec<(&'static str, &'static str)>> {
    if let Some(one) = place(text) {
        return Some(vec![one]);
    }
    if text.chars().count() < 3 || ANYWHERE.contains(&plain(text).as_str()) {
        return None;
    }
    covers(text, "")?;
    Some(COUNTRIES.iter().filter(|(code, _)| covers(text, code) == Some(true)).copied().collect())
}

/// The continent a country is on, as Fundable names its regions ("africa",
/// "europe", "asia", "north-america", "south-america", "oceania").
pub fn continent(code: &str) -> Option<&'static str> {
    let code = code.trim().to_ascii_uppercase();
    let in_region = |word: &str| {
        REGIONS.iter().any(|(words, codes)| words.contains(word) && codes.split(' ').any(|c| c == code))
    };
    const SOUTH_AMERICA: &[&str] = &["AR", "BO", "BR", "CL", "CO", "EC", "GY", "PY", "PE", "SR", "UY", "VE"];
    if in_region("africa") {
        Some("africa")
    } else if in_region("europe") {
        Some("europe")
    } else if in_region("asia") || in_region("middle east") {
        Some("asia")
    } else if SOUTH_AMERICA.contains(&code.as_str()) {
        Some("south-america")
    } else if in_region("north america") || in_region("latin america") {
        Some("north-america")
    } else if in_region("oceania") {
        Some("oceania")
    } else {
        None
    }
}

/// A case-insensitive Postgres regex for the region words that cover this
/// country code ("Pan-African", "EMEA"...), if any.
pub fn region_pattern(code: &str) -> Option<String> {
    let words: Vec<&str> = REGIONS
        .iter()
        .filter(|(_, codes)| codes.split(' ').any(|c| c == code))
        .map(|(words, _)| *words)
        .collect();
    (!words.is_empty()).then(|| words.join("|"))
}
