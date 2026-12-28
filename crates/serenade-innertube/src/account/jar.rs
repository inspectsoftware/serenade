use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serenade_core::{Cookie, Token};
use sha1::{Digest, Sha1};

use crate::request::ORIGIN;

const HOME: &str = "youtube.com";
const PROOFS: [(&str, &str); 3] = [
    ("SAPISIDHASH", "SAPISID"),
    ("SAPISID1PHASH", "__Secure-1PAPISID"),
    ("SAPISID3PHASH", "__Secure-3PAPISID"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CookieJar(Vec<Cookie>);

impl CookieJar {
    pub fn new(cookies: Vec<Cookie>) -> Self {
        Self(cookies)
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice(bytes).ok().map(Self)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(&self.0).expect("cookies are plain data")
    }

    pub fn cookies(&self) -> &[Cookie] {
        &self.0
    }

    pub fn is_signed_in(&self) -> bool {
        PROOFS
            .iter()
            .any(|(_, cookie)| self.value(cookie).is_some())
    }

    pub fn has(&self, name: &str) -> bool {
        self.value(name).is_some()
    }

    pub fn take(&mut self, host: &str, set_cookie: &str, now: SystemTime) {
        let Some((cookie, is_over)) = read(host, set_cookie, now) else {
            return;
        };
        let same = |known: &Cookie| {
            known.name == cookie.name && known.domain == cookie.domain && known.path == cookie.path
        };
        match self.0.iter().position(same) {
            Some(at) if is_over => drop(self.0.remove(at)),
            Some(at) => self.0[at] = cookie,
            None if is_over => {}
            None => self.0.push(cookie),
        }
    }

    fn value(&self, name: &str) -> Option<&Token> {
        self.0
            .iter()
            .find(|cookie| cookie.name == name && !cookie.value.expose().is_empty())
            .map(|cookie| &cookie.value)
    }

    pub(crate) fn header_for(&self, host: &str) -> String {
        self.0
            .iter()
            .filter(|cookie| belongs_to(&cookie.domain, host))
            .map(|cookie| format!("{}={}", cookie.name, cookie.value.expose()))
            .collect::<Vec<_>>()
            .join("; ")
    }

    pub(super) fn proof(&self, now: SystemTime) -> String {
        let seconds = now
            .duration_since(UNIX_EPOCH)
            .map(|since| since.as_secs())
            .unwrap_or_default();
        PROOFS
            .iter()
            .filter_map(|(scheme, cookie)| {
                let secret = self.value(cookie)?.expose();
                let hash = Sha1::digest(format!("{seconds} {secret} {ORIGIN}"));
                let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
                Some(format!("{scheme} {seconds}_{hash}"))
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn read(host: &str, set_cookie: &str, now: SystemTime) -> Option<(Cookie, bool)> {
    let mut parts = set_cookie.split(';').map(str::trim);
    let (name, value) = parts.next()?.split_once('=')?;
    let (mut domain, mut path) = (host.to_owned(), "/".to_owned());
    let (mut lasts, mut ends_at) = (None, None);
    for part in parts {
        let (attribute, value) = part.split_once('=').unwrap_or((part, ""));
        let value = value.trim();
        match attribute.trim().to_ascii_lowercase().as_str() {
            "domain" if !value.is_empty() => {
                domain = format!(".{}", value.trim_start_matches('.').to_ascii_lowercase());
            }
            "path" if value.starts_with('/') => path = value.to_owned(),
            "max-age" => lasts = value.parse::<i64>().ok(),
            "expires" => ends_at = httpdate::parse_http_date(&value.replace('-', " ")).ok(),
            _ => {}
        }
    }
    let is_ours = domain.trim_start_matches('.') == HOME || domain.ends_with(".youtube.com");
    if name.is_empty() || !is_ours || !belongs_to(&domain, host) {
        return None;
    }
    let is_over = match lasts {
        Some(seconds) => seconds <= 0,
        None => ends_at.is_some_and(|end| end <= now + Duration::from_secs(1)),
    };
    let cookie = Cookie {
        name: name.to_owned(),
        value: Token::new(value),
        domain,
        path,
    };
    Some((cookie, is_over))
}

fn belongs_to(domain: &str, host: &str) -> bool {
    match domain.strip_prefix('.') {
        Some(parent) => host == parent || host.ends_with(domain),
        None => host == domain,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(name: &str, value: &str, domain: &str) -> Cookie {
        Cookie {
            name: name.into(),
            value: Token::new(value),
            domain: domain.into(),
            path: "/".into(),
        }
    }

    fn taken(jar: &CookieJar, host: &str, line: &str) -> CookieJar {
        let mut jar = jar.clone();
        jar.take(host, line, UNIX_EPOCH + Duration::from_secs(1_767_225_600));
        jar
    }

    #[test]
    fn a_jar_without_a_proof_cookie_is_signed_out() {
        assert!(!CookieJar::new(vec![]).is_signed_in());
        assert!(!CookieJar::new(vec![cookie("SAPISID", "", ".youtube.com")]).is_signed_in());
        assert!(!CookieJar::new(vec![cookie("SOCS", "CAI", ".youtube.com")]).is_signed_in());
        assert!(
            CookieJar::new(vec![cookie("__Secure-3PAPISID", "x", ".youtube.com")]).is_signed_in()
        );
    }

    #[test]
    fn cookies_reach_only_their_own_domain() {
        let jar = CookieJar::new(vec![
            cookie("SID", "wide", ".youtube.com"),
            cookie("ONLY", "music", "music.youtube.com"),
            cookie("OTHER", "google", ".google.com"),
        ]);
        assert_eq!(jar.header_for("music.youtube.com"), "SID=wide; ONLY=music");
        assert_eq!(jar.header_for("s.youtube.com"), "SID=wide");
        assert_eq!(jar.header_for("notyoutube.com"), "");
    }

    #[test]
    fn the_proof_matches_the_web_player() {
        let jar = CookieJar::new(vec![
            cookie("SAPISID", "abc/def", ".youtube.com"),
            cookie("__Secure-3PAPISID", "abc/def", ".youtube.com"),
        ]);
        let now = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let hash = "523b01f033dd8ed738175261f406736fe239c73d";
        assert_eq!(
            jar.proof(now),
            format!("SAPISIDHASH 1700000000_{hash} SAPISID3PHASH 1700000000_{hash}")
        );
    }

    #[test]
    fn a_new_value_replaces_the_old_one() {
        let jar = CookieJar::new(vec![cookie("__Secure-1PSIDTS", "old", ".youtube.com")]);
        let line = "__Secure-1PSIDTS=sidts-a=b; expires=Tue, 28-Dec-2027 20:00:00 GMT; path=/; domain=.youtube.com; Secure; HttpOnly";
        let renewed = taken(&jar, "accounts.youtube.com", line);
        assert_eq!(
            renewed.cookies(),
            [cookie("__Secure-1PSIDTS", "sidts-a=b", ".youtube.com")]
        );
        let other = taken(&jar, "music.youtube.com", "SIDCC=x; Domain=youtube.com");
        assert_eq!(other.cookies().len(), 2);
        assert_eq!(other.cookies()[1].domain, ".youtube.com");
        let own = taken(&jar, "music.youtube.com", "YSC=x");
        assert_eq!(own.cookies()[1].domain, "music.youtube.com");
    }

    #[test]
    fn a_cookie_that_ends_is_gone() {
        let jar = CookieJar::new(vec![cookie("SIDCC", "x", ".youtube.com")]);
        for end in ["max-age=0", "Expires=Thu, 01-Jan-1970 00:00:00 GMT"] {
            let line = format!("SIDCC=; {end}; domain=.youtube.com");
            assert_eq!(taken(&jar, "music.youtube.com", &line).cookies(), []);
        }
        let lasting =
            "SIDCC=y; max-age=60; Expires=Thu, 01-Jan-1970 00:00:00 GMT; domain=.youtube.com";
        assert!(taken(&jar, "music.youtube.com", lasting).has("SIDCC"));
    }

    #[test]
    fn a_cookie_for_another_site_is_not_taken() {
        let jar = CookieJar::new(vec![]);
        for line in [
            "SID=x; domain=.google.com",
            "SID=x; domain=.com",
            "SID=x; domain=www.youtube.com",
            "no cookie at all",
            "=x",
        ] {
            assert_eq!(taken(&jar, "music.youtube.com", line).cookies(), []);
        }
    }

    #[test]
    fn a_jar_survives_its_file() {
        let jar = CookieJar::new(vec![cookie("SID", "a/b\"c", ".youtube.com")]);
        assert_eq!(CookieJar::from_bytes(&jar.to_bytes()), Some(jar));
        assert_eq!(CookieJar::from_bytes(b"garbage"), None);
    }
}
