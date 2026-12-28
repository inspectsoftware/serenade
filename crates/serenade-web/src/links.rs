use tao::event_loop::EventLoopProxy;
use url::Url;

use crate::News;

const CONSENT: &str = "consent.";
const PLAYER_SITES: [&str; 3] = ["youtube.com", "youtube-nocookie.com", "google.com"];

pub fn is_secure(url: &str) -> bool {
    url.starts_with("https://") || url == "about:blank"
}

pub fn is_consent_page(url: &str) -> bool {
    host(url).is_some_and(|host| host.starts_with(CONSENT))
}

pub fn is_player_page(url: &str) -> bool {
    is_secure(url)
        && host(url).is_none_or(|host| {
            is_consent_page(url) || PLAYER_SITES.iter().any(|site| belongs_to(&host, site))
        })
}

pub fn open_outside(news: &EventLoopProxy<News>, url: &str) {
    if let Some(link) = outside(url) {
        let _ = news.send_event(News::OpenLink(link));
    }
}

fn outside(url: &str) -> Option<Url> {
    let url: Url = url.parse().ok()?;
    (url.scheme() == "https").then_some(url)
}

fn host(url: &str) -> Option<String> {
    Some(Url::parse(url).ok()?.host_str()?.to_owned())
}

fn belongs_to(host: &str, site: &str) -> bool {
    host.strip_suffix(site)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_secure_pages_open() {
        assert!(is_secure("https://login.company.example/sso"));
        assert!(is_secure("about:blank"));
        for url in [
            "http://accounts.google.com/",
            "file:///C:/",
            "ms-settings:privacy",
            "javascript:alert(1)",
        ] {
            assert!(!is_secure(url), "{url}");
            assert!(!is_player_page(url), "{url}");
            assert!(outside(url).is_none(), "{url}");
        }
    }

    #[test]
    fn the_player_stays_on_the_sites_of_youtube() {
        for url in [
            "https://music.youtube.com/watch?v=gAjR4_CbPpQ",
            "https://consent.youtube.com/m?continue=x",
            "https://youtube.com/",
            "about:blank",
        ] {
            assert!(is_player_page(url), "{url}");
        }
        for url in [
            "https://notyoutube.com/",
            "https://youtube.com.evil.example/",
        ] {
            assert!(!is_player_page(url), "{url}");
        }
    }

    #[test]
    fn the_consent_page_is_recognised() {
        assert!(is_consent_page("https://consent.youtube.com/m?continue=x"));
        assert!(!is_consent_page("https://music.youtube.com/?consent.=1"));
    }
}
