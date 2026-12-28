use std::path::Path;

use osmia_core::Cookie;
use tao::{
    dpi::LogicalSize,
    event_loop::{EventLoopProxy, EventLoopWindowTarget},
    window::{Window, WindowBuilder},
};
use url::Url;
use wry::{NewWindowResponse, WebView, WebViewBuilder, WebViewBuilderExtWindows};

use crate::{
    News,
    environment::{self, OpenError, StoredCookies},
    profile::SessionProfile,
};

const START: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";
const HOME: &str = "https://music.youtube.com/";
const HOME_HOST: &str = "music.youtube.com";
const GOOGLE_HOST: &str = "accounts.google.com";
const PROOF_COOKIE: &str = "SAPISID";

pub enum Progress {
    Refused,
}

pub struct SignInWindow {
    webview: WebView,
    window: Window,
    title: String,
    refused: bool,
    _profile: SessionProfile,
}

impl SignInWindow {
    pub fn open(
        target: &EventLoopWindowTarget<News>,
        data: &Path,
        title: String,
    ) -> Result<Self, OpenError> {
        let profile = SessionProfile::create(data).map_err(OpenError::Profile)?;
        let environment = environment::create(profile.folder())?;
        let window = WindowBuilder::new()
            .with_title(&title)
            .with_inner_size(LogicalSize::new(480.0, 720.0))
            .with_min_inner_size(LogicalSize::new(360.0, 480.0))
            .build(target)
            .map_err(OpenError::Window)?;
        let webview = WebViewBuilder::new()
            .with_environment(environment)
            .with_url(START)
            .with_navigation_handler(|url| is_secure(&url))
            .with_new_window_req_handler(|url, _| {
                if is_secure(&url) {
                    NewWindowResponse::Allow
                } else {
                    NewWindowResponse::Deny
                }
            })
            .build(&window)
            .map_err(OpenError::Wry)?;
        window.set_focus();
        Ok(Self {
            webview,
            window,
            title,
            refused: false,
            _profile: profile,
        })
    }

    pub fn check(&mut self, news: &EventLoopProxy<News>) -> Option<Progress> {
        let url: Url = self.webview.url().ok()?.parse().ok()?;
        let host = url.host_str()?;
        self.window.set_title(&format!("{host} - {}", self.title));
        if host == HOME_HOST {
            let news = news.clone();
            let asked = environment::read_cookies(&self.webview, HOME, move |cookies| {
                let _ = news.send_event(News::Cookies(cookies));
            });
            if let Err(error) = asked {
                eprintln!("the cookies could not be read: {error}");
            }
        }
        if was_refused(&url) && !self.refused {
            self.refused = true;
            return Some(Progress::Refused);
        }
        None
    }

    pub fn finish(&mut self, cookies: StoredCookies) -> Option<Vec<Cookie>> {
        let signed_in = cookies
            .iter()
            .any(|cookie| cookie.name == PROOF_COOKIE && !cookie.value.expose().is_empty());
        signed_in.then_some(cookies)
    }
}

fn is_secure(url: &str) -> bool {
    url.starts_with("https://") || url == "about:blank"
}

fn was_refused(url: &Url) -> bool {
    url.host_str() == Some(GOOGLE_HOST) && url.path().ends_with("/signin/rejected")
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
        }
    }

    #[test]
    fn the_refusal_page_is_recognised() {
        let refused = |url: &str| was_refused(&url.parse().unwrap());
        assert!(refused(
            "https://accounts.google.com/v3/signin/rejected?rrk=46"
        ));
        assert!(refused("https://accounts.google.com/signin/rejected"));
        assert!(!refused("https://accounts.google.com/v3/signin/identifier"));
        assert!(!refused("https://evil.example/signin/rejected"));
    }
}
