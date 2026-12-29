use std::{
    fs,
    path::{Path, PathBuf},
};

use serenade_core::Cookie;
use tao::{event_loop::EventLoopWindowTarget, window::WindowBuilder};
use url::Url;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment;
use wry::{WebView, WebViewBuilder, WebViewBuilderExtWindows};

use crate::{
    News,
    environment::{self, OpenError},
    profile::SessionProfile,
};

const UNSEEN_PLAYER: &str = "--autoplay-policy=no-user-gesture-required \
    --disable-background-timer-throttling \
    --disable-renderer-backgrounding \
    --disable-backgrounding-occluded-windows \
    --disable-features=HardwareMediaKeyHandling";
const NOWHERE: &str = "about:blank";
const HOME: &str = "https://www.youtube.com/";
const CONSENT_COOKIES: [&str; 2] = ["SOCS", "CONSENT"];
const SWITCH_CHANNEL: &str = "https://www.youtube.com/signin?action_handle_signin=true";

/// The browser profile in which a page opens, and the cookies it needs first.
pub struct Room {
    environment: ICoreWebView2Environment,
    cookies: Vec<Cookie>,
    is_private: bool,
    channel: Option<Channel>,
}

#[derive(Clone)]
struct Channel {
    auth_user: u32,
    page_id: Option<String>,
}

pub struct Guest {
    folder: PathBuf,
    is_private: bool,
    room: Option<Room>,
}

pub struct Member {
    room: Room,
    _profile: SessionProfile,
}

impl Room {
    pub fn builder<'a>(&self, url: &str) -> WebViewBuilder<'a> {
        let first = if self.cookies.is_empty() {
            url
        } else {
            NOWHERE
        };
        WebViewBuilder::new()
            .with_environment(self.environment.clone())
            .with_incognito(self.is_private)
            .with_url(first)
    }

    /// Lets a page that was built with [`Room::builder`] go to its address.
    pub fn enter(&self, webview: &WebView, url: &str) -> Result<(), OpenError> {
        if self.cookies.is_empty() {
            return Ok(());
        }
        environment::set_cookies(webview, &self.cookies)?;
        let url = match &self.channel {
            Some(channel) => channel.address(url),
            None => url.to_owned(),
        };
        webview.load_url(&url).map_err(OpenError::Wry)
    }
}

impl Channel {
    fn address(&self, url: &str) -> String {
        let user = self.auth_user.to_string();
        let Some(page_id) = &self.page_id else {
            return with(url, &[("authuser", &user)]);
        };
        let next = [("authuser", &*user), ("pageid", page_id), ("next", url)];
        with(SWITCH_CHANNEL, &next)
    }
}

impl Guest {
    pub fn new(data: &Path) -> Self {
        Self {
            folder: data.join("web").join("guest"),
            is_private: false,
            room: None,
        }
    }

    pub fn be_private(&mut self) {
        self.is_private = true;
        self.room = None;
    }

    pub fn room(&mut self, target: &EventLoopWindowTarget<News>) -> Result<&Room, OpenError> {
        let room = match self.room.take() {
            Some(room) => room,
            None => self.open(target)?,
        };
        Ok(self.room.insert(room))
    }

    fn open(&self, target: &EventLoopWindowTarget<News>) -> Result<Room, OpenError> {
        fs::create_dir_all(&self.folder).map_err(OpenError::Profile)?;
        let environment = environment::create(&self.folder, UNSEEN_PLAYER)?;
        let cookies = if self.is_private {
            kept_consent(target, &environment)?
        } else {
            Vec::new()
        };
        Ok(Room {
            environment,
            cookies,
            is_private: self.is_private,
            channel: None,
        })
    }
}

impl Member {
    pub fn open(
        data: &Path,
        cookies: Vec<Cookie>,
        auth_user: u32,
        page_id: Option<String>,
    ) -> Result<Self, OpenError> {
        let profile = SessionProfile::create(data).map_err(OpenError::Profile)?;
        let room = Room {
            environment: environment::create(profile.folder(), UNSEEN_PLAYER)?,
            cookies,
            is_private: false,
            channel: Some(Channel { auth_user, page_id }),
        };
        Ok(Self {
            room,
            _profile: profile,
        })
    }

    pub fn room(&self) -> &Room {
        &self.room
    }
}

/// The answer to YouTube's cookie question, which was given outside private mode.
fn kept_consent(
    target: &EventLoopWindowTarget<News>,
    environment: &ICoreWebView2Environment,
) -> Result<Vec<Cookie>, OpenError> {
    let window = WindowBuilder::new()
        .with_visible(false)
        .build(target)
        .map_err(OpenError::Window)?;
    let page = WebViewBuilder::new()
        .with_environment(environment.clone())
        .with_url(NOWHERE)
        .build(&window)
        .map_err(OpenError::Wry)?;
    let mut cookies = environment::wait_for_cookies(&page, HOME)?;
    cookies.retain(|cookie| CONSENT_COOKIES.contains(&cookie.name.as_str()));
    Ok(cookies)
}

fn with(url: &str, more: &[(&str, &str)]) -> String {
    let mut url = Url::parse(url).expect("the page addresses are fixed");
    url.query_pairs_mut().extend_pairs(more);
    url.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SONG: &str = "https://music.youtube.com/watch?v=gAjR4_CbPpQ&hl=en";

    #[test]
    fn a_brand_channel_is_chosen_before_the_song_opens() {
        let channel = |page_id: Option<&str>| Channel {
            auth_user: 1,
            page_id: page_id.map(str::to_owned),
        };
        assert_eq!(
            channel(None).address(SONG),
            "https://music.youtube.com/watch?v=gAjR4_CbPpQ&hl=en&authuser=1"
        );
        assert_eq!(
            channel(Some("777")).address(SONG),
            "https://www.youtube.com/signin?action_handle_signin=true&authuser=1&pageid=777\
             &next=https%3A%2F%2Fmusic.youtube.com%2Fwatch%3Fv%3DgAjR4_CbPpQ%26hl%3Den"
        );
    }
}
