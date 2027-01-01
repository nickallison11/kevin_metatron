//! Company domains: what proves someone is from a firm (2026-12-14).
//!
//! An account's email is always confirmed (sign-up code, a provider's
//! verified address, or a code over WhatsApp/Telegram), so an address at a
//! company's domain shows the person reads that company's mail. Webmail and
//! website-builder domains prove nothing: anyone can get an address or a
//! page there.

/// Webmail: only the exact address counts, never the domain.
const FREE_MAIL: &[&str] = &[
    "gmail.com", "googlemail.com", "outlook.com", "hotmail.com", "live.com", "msn.com", "yahoo.com", "ymail.com",
    "icloud.com", "me.com", "mac.com", "aol.com", "proton.me", "protonmail.com", "pm.me", "gmx.com", "gmx.net",
    "gmx.de", "gmx.at", "web.de", "mail.com", "zoho.com", "yandex.com", "yandex.ru", "qq.com", "163.com", "126.com",
    "mail.ru", "hey.com", "fastmail.com", "tutanota.com", "tuta.io", "duck.com",
];

/// Hosts where anyone can make a page (or a profile): never a company domain.
const SHARED_HOSTS: &[&str] = &[
    "notion.site", "notion.so", "carrd.co", "webflow.io", "linktr.ee", "wixsite.com", "wix.com", "squarespace.com",
    "wordpress.com", "github.io", "vercel.app", "netlify.app", "framer.website", "framer.ai", "framer.app",
    "super.site", "about.me", "linkedin.com", "medium.com", "substack.com", "beehiiv.com", "typedream.app",
    "canva.site", "my.canva.site", "sites.google.com", "google.com", "bit.ly", "x.com", "twitter.com",
    "facebook.com", "instagram.com", "angel.co", "wellfound.com", "crunchbase.com", "f6s.com", "gust.com",
    "herokuapp.com", "pages.dev", "web.app", "firebaseapp.com", "glitch.me", "bubbleapps.io", "softr.app",
];

pub fn is_free_mail(domain: &str) -> bool {
    FREE_MAIL.contains(&domain)
        || ["yahoo.", "hotmail.", "outlook.", "live.", "gmx.", "aol."].iter().any(|p| domain.starts_with(p))
}

fn is_shared_host(domain: &str) -> bool {
    SHARED_HOSTS.iter().any(|h| domain == *h || domain.ends_with(&format!(".{h}")))
}

/// "Iris@Floodgate.com" -> "floodgate.com".
pub fn domain_of(email: &str) -> Option<String> {
    let e = email.trim().to_lowercase();
    let (local, domain) = e.rsplit_once('@')?;
    (!local.is_empty() && domain.contains('.') && !domain.starts_with('.')).then(|| domain.to_string())
}

/// "https://www.Floodgate.com/team" -> "floodgate.com"; None for a shared
/// host or anything that isn't a web address.
pub fn site_domain(url: &str) -> Option<String> {
    let u = url.trim().to_lowercase();
    let rest = u.strip_prefix("https://").or_else(|| u.strip_prefix("http://")).unwrap_or(&u);
    let host = rest.split(['/', '?', '#']).next()?.split(':').next()?.trim_end_matches('.');
    let host = host.strip_prefix("www.").unwrap_or(host);
    let ok = host.contains('.')
        && !host.contains('@')
        && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    (ok && !is_shared_host(host)).then(|| host.to_string())
}

/// The company domain an email can prove: None for webmail.
pub fn company_domain_of_email(email: &str) -> Option<String> {
    domain_of(email).filter(|d| !is_free_mail(d) && !is_shared_host(d))
}

/// Whether `domain` is `company` or one of its subdomains (eu.floodgate.com).
pub fn at_domain(domain: &str, company: &str) -> bool {
    domain == company || domain.ends_with(&format!(".{company}"))
}

/// Whether an email is at a company's domain (never true for webmail).
pub fn email_at(email: &str, company: &str) -> bool {
    company_domain_of_email(email).map(|d| at_domain(&d, company)).unwrap_or(false)
}

/// The address without a "+tag": kevin.metatron.testing+claim1@gmail.com ->
/// kevin.metatron.testing@gmail.com.
pub fn base_address(email: &str) -> String {
    let e = email.trim().to_lowercase();
    match e.rsplit_once('@') {
        Some((local, domain)) => format!("{}@{domain}", local.split('+').next().unwrap_or(local)),
        None => e,
    }
}

/// A web address as people type it, ready to be a link: "acme.com" becomes
/// "https://acme.com". Text that isn't an address stays as typed; empty = None.
pub fn web_address(raw: Option<&str>) -> Option<String> {
    let v = raw?.trim();
    if v.is_empty() {
        return None;
    }
    // Only web links: "javascript:" and the like are never kept.
    let scheme = v.split_once(':').filter(|(s, rest)| {
        s.starts_with(|c: char| c.is_ascii_alphabetic())
            && s.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
            && (rest.starts_with("//") || !s.contains('.'))
            && !rest.starts_with(char::is_whitespace)
    });
    if scheme.is_some_and(|(s, _)| !s.eq_ignore_ascii_case("http") && !s.eq_ignore_ascii_case("https")) {
        return None;
    }
    let bare = v.contains('.') && !v.contains("://") && !v.contains('@') && !v.contains(char::is_whitespace);
    Some(if bare { format!("https://{}", v.trim_start_matches('/')) } else { v.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains() {
        assert_eq!(site_domain("https://www.Floodgate.com/team").as_deref(), Some("floodgate.com"));
        assert_eq!(site_domain("floodgate.com").as_deref(), Some("floodgate.com"));
        assert_eq!(site_domain("https://acme.notion.site/"), None);
        assert_eq!(site_domain("https://linkedin.com/company/acme"), None);
        assert_eq!(site_domain("not a url"), None);
        assert_eq!(company_domain_of_email("iris@floodgate.com").as_deref(), Some("floodgate.com"));
        assert_eq!(company_domain_of_email("iris@gmail.com"), None);
        assert!(email_at("ann@eu.floodgate.com", "floodgate.com"));
        assert!(!email_at("x@floodgate.com.evil.io", "floodgate.com"));
        assert!(!email_at("x@notfloodgate.com", "floodgate.com"));
        assert_eq!(base_address("a.b+x@gmail.com"), "a.b@gmail.com");
    }

    #[test]
    fn web_address_adds_https_only_when_missing() {
        let w = |v: &str| web_address(Some(v));
        assert_eq!(w(" metatron.id ").as_deref(), Some("https://metatron.id"));
        assert_eq!(w("www.acme.com/about?x=1").as_deref(), Some("https://www.acme.com/about?x=1"));
        assert_eq!(w("https://acme.com").as_deref(), Some("https://acme.com"));
        assert_eq!(w("http://acme.com").as_deref(), Some("http://acme.com"));
        assert_eq!(w("HTTPS://acme.com").as_deref(), Some("HTTPS://acme.com"));
        assert_eq!(w("acme.com:8080/x").as_deref(), Some("https://acme.com:8080/x"));
        assert_eq!(w("javascript:alert(1)"), None);
        assert_eq!(w(" JavaScript:alert(document.cookie)"), None);
        assert_eq!(w("data:text/html,x"), None);
        assert_eq!(w("ftp://acme.com"), None);
        assert_eq!(w("soon: acme").as_deref(), Some("soon: acme"));
        assert_eq!(w("not yet").as_deref(), Some("not yet"));
        assert_eq!(w("  "), None);
        assert_eq!(web_address(None), None);
    }
}
