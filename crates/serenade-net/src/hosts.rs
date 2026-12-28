use url::Url;

const ALLOWED: &[&str] = &[
    "music.youtube.com",
    "www.youtube.com",
    "s.youtube.com",
    "accounts.youtube.com",
    "*.googlevideo.com",
    "*.ytimg.com",
    "*.ggpht.com",
    "*.googleusercontent.com",
    "lrclib.net",
    "sponsor.ajay.app",
    "ws.audioscrobbler.com",
    "api.listenbrainz.org",
    "raw.githubusercontent.com",
    "github.com",
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];

pub fn allows(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url
            .host_str()
            .is_some_and(|host| ALLOWED.iter().any(|rule| matches(rule, host)))
}

pub fn is_youtube(url: &Url) -> bool {
    url.host_str()
        .is_some_and(|host| matches("*.youtube.com", host))
}

fn matches(rule: &str, host: &str) -> bool {
    match rule.strip_prefix('*') {
        Some(suffix) => host.len() > suffix.len() && host.ends_with(suffix),
        None => host == rule,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(url: &str) -> bool {
        allows(&url.parse().unwrap())
    }

    #[test]
    fn listed_hosts_pass() {
        assert!(allowed("https://music.youtube.com/youtubei/v1/browse"));
        assert!(allowed(
            "https://rr3---sn-abc.googlevideo.com/videoplayback"
        ));
        assert!(allowed("https://MUSIC.youtube.com/"));
    }

    #[test]
    fn everything_else_is_refused() {
        for url in [
            "http://music.youtube.com/",
            "https://music.youtube.com:8443/",
            "https://user@music.youtube.com/",
            "https://googlevideo.com/",
            "https://evilgooglevideo.com/",
            "https://music.youtube.com.evil.example/",
            "https://www.google-analytics.com/",
            "https://127.0.0.1/",
            "file:///C:/Windows/win.ini",
        ] {
            assert!(!allowed(url), "{url}");
        }
    }
}
